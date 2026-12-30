//! The encrypted store: hosts, private keys, the MCP token and the settings.
//!
//! A random data key encrypts the contents; the master password only wraps
//! that key (Argon2id → AES-256-GCM), so changing the password re-encrypts 32
//! bytes. The derivation parameters are part of the authenticated data: a file
//! edited to weaken them does not open.
//!
//! A PIN is a second, short way to the data key, good only while this process
//! runs: what it opens is stored inside the encrypted contents, so the file
//! alone never lets anyone try all the PINs. After a few wrong ones only the
//! master password helps. It stands in for the master password everywhere but
//! in `backup` and `change_password`: with either, a few digits would be
//! enough to carry every key away for good.
//!
//! The approval mode lives in here on purpose. In a plain file, an agent
//! running on this machine could turn the prompts off by editing it.

use aes_gcm::{
    Aes256Gcm, Nonce,
    aead::{Aead, KeyInit, Payload},
};
use argon2::{Algorithm, Argon2, Params, Version};
use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use unicode_normalization::UnicodeNormalization;
use zeroize::Zeroizing;

pub const MIN_PASSWORD: usize = 8;
/// Wrong PINs in a row before the master password is needed.
pub const PIN_TRIES: u8 = 5;

/// 64 MiB, 3 passes: a few hundred milliseconds per attempt.
const KDF: Kdf = Kdf { memory: 64 * 1024, passes: 3, lanes: 1 };

#[derive(Debug, PartialEq, Eq, Clone, Copy, thiserror::Error)]
pub enum VaultError {
    #[error("主密码不正确")]
    BadPassword,
    #[error("主密码至少需要 8 个字符")]
    WeakPassword,
    #[error("保险库已锁定")]
    Locked,
    #[error("保险库已经存在")]
    Exists,
    #[error("还没有创建保险库")]
    Missing,
    #[error("保险库文件已损坏或被改动，无法读取")]
    Corrupt,
    #[error("无法写入保险库文件")]
    Write,
    #[error("这不是 SSH Helper 的备份文件")]
    NotBackup,
    #[error("PIN 需要是 4 位或 6 位数字")]
    WeakPin,
    #[error("PIN 不正确，还可以试 {0} 次")]
    BadPin(u8),
    #[error("PIN 已停用，请输入主密码")]
    PinOff,
    #[error("每段密钥至少需要 8 个字符，两段不能相同")]
    WeakBackupKeys,
    #[error("两段密钥与这个备份不匹配")]
    BadBackupKeys,
}

impl VaultError {
    pub fn code(self) -> &'static str {
        match self {
            VaultError::BadPassword => "bad_password",
            VaultError::WeakPassword => "weak_password",
            VaultError::Locked => "locked",
            VaultError::Exists => "exists",
            VaultError::Missing => "missing",
            VaultError::Corrupt => "vault_corrupt",
            VaultError::Write => "write_failed",
            VaultError::NotBackup => "not_backup",
            VaultError::WeakPin => "weak_pin",
            VaultError::BadPin(_) => "bad_pin",
            VaultError::PinOff => "pin_off",
            VaultError::WeakBackupKeys => "weak_backup_keys",
            VaultError::BadBackupKeys => "bad_backup_keys",
        }
    }
}

type Result<T> = std::result::Result<T, VaultError>;

// ── contents ────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum AuthKind {
    #[default]
    Key,
    Agent,
    Password,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Host {
    pub id: String,
    pub alias: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    #[serde(default)]
    pub auth: AuthKind,
    #[serde(default)]
    pub key_id: Option<String>,
    /// The host this one is reached through.
    #[serde(default)]
    pub jump_id: Option<String>,
    #[serde(default)]
    pub remark: String,
    #[serde(default)]
    pub hidden: bool,
    /// The trusted host key, in OpenSSH form (`ssh-ed25519 AAAA…`).
    #[serde(default)]
    pub host_key: Option<String>,
}

/// A git server, as an SSH config names it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Site {
    pub alias: String,
    pub host: String,
    pub port: u16,
}

/// No `Debug`: it must not be possible to print one by accident.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Key {
    pub id: String,
    pub name: String,
    /// The key as it was given, in its own (possibly encrypted) format.
    pub private_key: Zeroizing<String>,
    #[serde(default)]
    pub passphrase: Option<Zeroizing<String>>,
    #[serde(rename = "type")]
    pub kind: String,
    pub fingerprint: String,
    pub public_key: String,
    /// Unix seconds.
    pub created_at: u64,
    /// What its file was called where it came from.
    #[serde(default)]
    pub file: Option<String>,
    /// The git servers it is for.
    #[serde(default)]
    pub sites: Vec<Site>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ApprovalMode {
    /// Each answer is for this operation, or for that session on that host for
    /// `grant_minutes`. 0.3.0 had `once` too, which asked in the same way.
    #[default]
    #[serde(alias = "once")]
    Ask,
    /// The master password, or the PIN, with each answer.
    Password,
    Off,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub approval: ApprovalMode,
    /// How long "do not ask again" lasts.
    pub grant_minutes: u32,
    /// Lock after this many idle minutes; 0 never locks.
    pub auto_lock_minutes: u32,
    /// Seconds one tool call may keep its client waiting; None picks by client.
    pub max_call_seconds: Option<u32>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { approval: ApprovalMode::Ask, grant_minutes: 10, auto_lock_minutes: 0, max_call_seconds: None }
    }
}

#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Contents {
    pub hosts: Vec<Host>,
    pub keys: Vec<Key>,
    /// Login passwords by host id. Apart from `Host`, which is printable and
    /// goes to the window.
    pub passwords: BTreeMap<String, Zeroizing<String>>,
    pub token: Zeroizing<String>,
    pub settings: Settings,
    pub pin: Option<Pin>,
}

// ── the file ────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, Serialize, Deserialize)]
struct Kdf {
    memory: u32,
    passes: u32,
    lanes: u32,
}

#[derive(Clone, Serialize, Deserialize)]
struct Sealed {
    nonce: String,
    data: String,
}

#[derive(Clone, Serialize, Deserialize)]
struct File {
    version: u32,
    kdf: Kdf,
    salt: String,
    key: Sealed,
    contents: Sealed,
}

/// The data key, sealed with a PIN. Never on disk outside the contents.
#[derive(Clone, Serialize, Deserialize)]
pub struct Pin {
    digits: usize,
    kdf: Kdf,
    salt: String,
    key: Sealed,
}

/// A backup has keys of its own, in two parts. Inside is the vault's file as it
/// is, with its master password and PIN, and the key that opens it.
#[derive(Serialize, Deserialize)]
struct Backup {
    backup: u32,
    kdf: Kdf,
    salt: String,
    contents: Sealed,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Packed {
    vault: File,
    data_key: Zeroizing<String>,
}

/// What opens a backup.
pub enum Opener {
    Keys(Zeroizing<String>, Zeroizing<String>),
    /// Of the vault it is a copy of: backups made before 0.3, and what a
    /// restore set aside.
    Password(Zeroizing<String>),
}

type DataKey = Zeroizing<[u8; 32]>;

fn random<const N: usize>() -> [u8; N] {
    use rand::RngCore;
    let mut bytes = [0; N];
    rand::rng().fill_bytes(&mut bytes);
    bytes
}

/// What each part is bound to: its role, the file version and the derivation.
fn associated(part: &str, kdf: Kdf, salt: &str) -> String {
    format!("ssh-helper-vault/1/{part}/argon2id/{}/{}/{}/{salt}", kdf.memory, kdf.passes, kdf.lanes)
}

fn seal(key: &DataKey, plain: &[u8], aad: &str) -> Sealed {
    let nonce: [u8; 12] = random();
    let cipher = Aes256Gcm::new_from_slice(&key[..]).expect("a 32-byte key");
    let data = cipher.encrypt(&Nonce::from(nonce), Payload { msg: plain, aad: aad.as_bytes() }).expect("encrypting in memory");
    Sealed { nonce: BASE64.encode(nonce), data: BASE64.encode(data) }
}

fn unseal(key: &DataKey, sealed: &Sealed, aad: &str) -> Option<Zeroizing<Vec<u8>>> {
    let nonce: [u8; 12] = BASE64.decode(&sealed.nonce).ok()?.try_into().ok()?;
    let data = BASE64.decode(&sealed.data).ok()?;
    let cipher = Aes256Gcm::new_from_slice(&key[..]).ok()?;
    cipher.decrypt(&Nonce::from(nonce), Payload { msg: &data, aad: aad.as_bytes() }).ok().map(Zeroizing::new)
}

fn derive(password: &str, salt: &str, kdf: Kdf) -> Result<DataKey> {
    // Bounds: a tampered file must not make the app allocate the whole memory.
    if !(8 * 1024..=1024 * 1024).contains(&kdf.memory) || !(1..=20).contains(&kdf.passes) || !(1..=8).contains(&kdf.lanes) {
        return Err(VaultError::Corrupt);
    }
    let salt = BASE64.decode(salt).ok().filter(|salt| salt.len() >= 16).ok_or(VaultError::Corrupt)?;
    // The same password typed on another keyboard may be composed differently.
    let password: Zeroizing<String> = Zeroizing::new(password.nfkc().collect());
    let params = Params::new(kdf.memory, kdf.passes, kdf.lanes, Some(32)).map_err(|_| VaultError::Corrupt)?;
    let mut key: DataKey = Zeroizing::new([0; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(password.as_bytes(), &salt, &mut key[..])
        .map_err(|_| VaultError::Corrupt)?;
    Ok(key)
}

impl Pin {
    fn new(pin: &str, data_key: &DataKey) -> Result<Self> {
        if !matches!(pin.len(), 4 | 6) || !pin.bytes().all(|digit| digit.is_ascii_digit()) {
            return Err(VaultError::WeakPin);
        }
        let salt = BASE64.encode(random::<16>());
        let key = seal(&derive(pin, &salt, KDF)?, &data_key[..], &associated("pin", KDF, &salt));
        Ok(Pin { digits: pin.len(), kdf: KDF, salt, key })
    }

    /// None for another PIN.
    fn open(&self, pin: &str) -> Result<Option<DataKey>> {
        let plain = unseal(&derive(pin, &self.salt, self.kdf)?, &self.key, &associated("pin", self.kdf, &self.salt));
        Ok(plain.and_then(|plain| plain[..].try_into().ok()).map(Zeroizing::new))
    }
}

/// Both parts as one passphrase. Their order does not matter.
fn join_keys(first: &str, second: &str) -> Zeroizing<String> {
    let (first, second) = (first.trim(), second.trim());
    let (first, second) = if first <= second { (first, second) } else { (second, first) };
    Zeroizing::new(format!("{first}\n{second}"))
}

/// Two random parts of a backup's key, 100 bits each, easy to read and to type.
pub fn new_backup_keys() -> (Zeroizing<String>, Zeroizing<String>) {
    const LETTERS: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let part = || {
        let groups: Vec<String> = random::<20>().chunks(5).map(|group| group.iter().map(|byte| LETTERS[usize::from(byte % 32)] as char).collect()).collect();
        Zeroizing::new(groups.join("-"))
    };
    (part(), part())
}

/// Whether a backup opens with keys of its own; else with a master password.
pub fn backup_has_keys(bytes: &[u8]) -> Result<bool> {
    if serde_json::from_slice::<Backup>(bytes).is_ok() {
        return Ok(true);
    }
    serde_json::from_slice::<File>(bytes).map(|_| false).map_err(|_| VaultError::NotBackup)
}

fn open_backup(bytes: &[u8], opener: &Opener) -> Result<(File, DataKey)> {
    match opener {
        Opener::Password(password) => {
            let file: File = serde_json::from_slice(bytes).map_err(|_| VaultError::NotBackup)?;
            let data_key = file.unwrap(password)?;
            Ok((file, data_key))
        }
        Opener::Keys(first, second) => {
            let backup: Backup = serde_json::from_slice(bytes).ok().filter(|backup: &Backup| backup.backup == 1).ok_or(VaultError::NotBackup)?;
            let key = derive(&join_keys(first, second), &backup.salt, backup.kdf)?;
            let plain = unseal(&key, &backup.contents, &associated("backup", backup.kdf, &backup.salt)).ok_or(VaultError::BadBackupKeys)?;
            let packed: Packed = serde_json::from_slice(&plain).map_err(|_| VaultError::Corrupt)?;
            let data_key = BASE64.decode(packed.data_key.as_bytes()).map(Zeroizing::new).map_err(|_| VaultError::Corrupt)?;
            let data_key = data_key[..].try_into().map_err(|_| VaultError::Corrupt)?;
            Ok((packed.vault, Zeroizing::new(data_key)))
        }
    }
}

impl File {
    fn new(password: &str, data_key: &DataKey, contents: &Contents) -> Result<Self> {
        let mut file = File {
            version: 1,
            kdf: KDF,
            salt: String::new(),
            key: Sealed { nonce: String::new(), data: String::new() },
            contents: Sealed { nonce: String::new(), data: String::new() },
        };
        file.wrap(password, data_key)?;
        file.set_contents(data_key, contents);
        Ok(file)
    }

    fn wrap(&mut self, password: &str, data_key: &DataKey) -> Result<()> {
        if password.nfkc().count() < MIN_PASSWORD {
            return Err(VaultError::WeakPassword);
        }
        self.kdf = KDF;
        self.salt = BASE64.encode(random::<16>());
        let wrapping = derive(password, &self.salt, self.kdf)?;
        self.key = seal(&wrapping, &data_key[..], &associated("key", self.kdf, &self.salt));
        Ok(())
    }

    fn unwrap(&self, password: &str) -> Result<DataKey> {
        if self.version != 1 {
            return Err(VaultError::Corrupt);
        }
        let wrapping = derive(password, &self.salt, self.kdf)?;
        let plain = unseal(&wrapping, &self.key, &associated("key", self.kdf, &self.salt)).ok_or(VaultError::BadPassword)?;
        let bytes: [u8; 32] = plain[..].try_into().map_err(|_| VaultError::Corrupt)?;
        Ok(Zeroizing::new(bytes))
    }

    /// The contents have their own binding: a new password changes the
    /// derivation, but not the data key they are sealed with.
    fn set_contents(&mut self, data_key: &DataKey, contents: &Contents) {
        let plain = Zeroizing::new(serde_json::to_vec(contents).expect("plain data serializes"));
        self.contents = seal(data_key, &plain, "ssh-helper-vault/1/contents");
    }

    fn contents(&self, data_key: &DataKey) -> Result<Contents> {
        let plain = unseal(data_key, &self.contents, "ssh-helper-vault/1/contents").ok_or(VaultError::Corrupt)?;
        serde_json::from_slice(&plain).map_err(|_| VaultError::Corrupt)
    }
}

/// Replace `path` as a whole: a crash leaves either the old file or the new one.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let dir = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let temp = dir.join(format!(".{}.{}.tmp", path.file_name().unwrap_or_default().to_string_lossy(), uuid::Uuid::new_v4()));
    let written = (|| {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temp, path)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    written
}

/// The time now, for the name of a copy: `20261230-093000Z`.
pub fn stamp() -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |now| now.as_secs());
    let (days, seconds) = (now / 86400 + 719_468, now % 86400);
    // Days to a date, counting years from March.
    let (era, day) = (days / 146_097, days % 146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let (day, month) = (day - (153 * month + 2) / 5 + 1, if month < 10 { month + 3 } else { month - 9 });
    let year = era * 400 + year + u64::from(month <= 2);
    format!("{year:04}{month:02}{day:02}-{:02}{:02}{:02}Z", seconds / 3600, seconds / 60 % 60, seconds % 60)
}

// ── the vault ───────────────────────────────────────────────────────────────

struct Open {
    data_key: DataKey,
    contents: Contents,
}

#[derive(Default)]
struct State {
    /// Set when a file exists but cannot be parsed; only a restore replaces it.
    corrupt: bool,
    file: Option<File>,
    open: Option<Open>,
    /// Known since the vault was first opened in this run, with the tries left.
    /// Locking keeps it.
    pin: Option<(Pin, u8)>,
}

impl State {
    fn opened(&mut self, data_key: DataKey, contents: Contents) {
        self.pin = contents.pin.clone().map(|pin| (pin, PIN_TRIES));
        self.open = Some(Open { data_key, contents });
    }
}

pub struct Vault {
    path: PathBuf,
    state: Mutex<State>,
}

impl Vault {
    pub fn load(path: PathBuf) -> Self {
        let (file, corrupt) = match std::fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice(&bytes) {
                Ok(file) => (Some(file), false),
                Err(_) => (None, true),
            },
            Err(error) => (None, error.kind() != std::io::ErrorKind::NotFound),
        };
        Vault { path, state: Mutex::new(State { corrupt, file, ..State::default() }) }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn is_corrupt(&self) -> bool {
        self.state().corrupt
    }

    pub fn exists(&self) -> bool {
        let state = self.state();
        state.corrupt || state.file.is_some()
    }

    pub fn is_unlocked(&self) -> bool {
        self.state().open.is_some()
    }

    fn save(&self, file: &File) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(file).expect("plain data serializes");
        write_atomic(&self.path, &bytes).map_err(|_| VaultError::Write)
    }

    /// The header, for a derivation that runs without holding the lock.
    fn file(&self) -> Result<File> {
        let state = self.state();
        if state.corrupt {
            return Err(VaultError::Corrupt);
        }
        state.file.clone().ok_or(VaultError::Missing)
    }

    pub fn create(&self, password: &str, contents: Contents) -> Result<()> {
        if self.exists() {
            return Err(VaultError::Exists);
        }
        let data_key: DataKey = Zeroizing::new(random());
        let file = File::new(password, &data_key, &contents)?;
        let mut state = self.state();
        if state.file.is_some() {
            return Err(VaultError::Exists);
        }
        self.save(&file)?;
        *state = State { file: Some(file), ..State::default() };
        state.opened(data_key, contents);
        Ok(())
    }

    pub fn unlock(&self, password: &str) -> Result<()> {
        let data_key = self.file()?.unwrap(password)?;
        self.open_with(data_key)
    }

    /// Only after `unlock` in this run.
    pub fn unlock_pin(&self, pin: &str) -> Result<()> {
        let data_key = self.try_pin(pin)?;
        self.open_with(data_key)
    }

    fn open_with(&self, data_key: DataKey) -> Result<()> {
        let mut state = self.state();
        if state.open.is_none() {
            // Read what is stored now, not what was stored before the derivation.
            let contents = state.file.as_ref().ok_or(VaultError::Missing)?.contents(&data_key)?;
            state.opened(data_key, contents);
        }
        Ok(())
    }

    /// The data key, for the right PIN.
    fn try_pin(&self, given: &str) -> Result<DataKey> {
        let (pin, left) = {
            let mut state = self.state();
            let (pin, left) = state.pin.as_mut().filter(|(_, left)| *left > 0).ok_or(VaultError::PinOff)?;
            // Counted before it is tried: trying several at once gains nothing.
            *left -= 1;
            (pin.clone(), *left)
        };
        let Some(data_key) = pin.open(given)? else { return Err(if left == 0 { VaultError::PinOff } else { VaultError::BadPin(left) }) };
        self.allow_pin();
        Ok(data_key)
    }

    fn allow_pin(&self) {
        if let Some((_, left)) = &mut self.state().pin {
            *left = PIN_TRIES;
        }
    }

    pub fn verify_pin(&self, pin: &str) -> Result<()> {
        self.try_pin(pin).map(|_| ())
    }

    /// How many digits the PIN has, while one works.
    pub fn pin_digits(&self) -> Option<usize> {
        self.state().pin.as_ref().filter(|(_, left)| *left > 0).map(|(pin, _)| pin.digits)
    }

    /// Set the PIN, or another one.
    pub fn set_pin(&self, password: &str, pin: &str) -> Result<()> {
        self.seal_pin(&self.file()?.unwrap(password)?, pin)
    }

    /// Another PIN, for who knows the one there is.
    pub fn change_pin(&self, current: &str, pin: &str) -> Result<()> {
        self.seal_pin(&self.try_pin(current)?, pin)
    }

    fn seal_pin(&self, data_key: &DataKey, pin: &str) -> Result<()> {
        let sealed = Pin::new(pin, data_key)?;
        self.update(|contents| {
            contents.pin = Some(sealed.clone());
            Ok::<(), VaultError>(())
        })?;
        self.state().pin = Some((sealed, PIN_TRIES));
        Ok(())
    }

    pub fn clear_pin(&self) -> Result<()> {
        self.update(|contents| {
            contents.pin = None;
            Ok::<(), VaultError>(())
        })?;
        self.state().pin = None;
        Ok(())
    }

    pub fn lock(&self) {
        self.state().open = None;
    }

    /// Check the master password without changing anything.
    pub fn verify(&self, password: &str) -> Result<()> {
        self.file()?.unwrap(password)?;
        self.allow_pin();
        Ok(())
    }

    pub fn change_password(&self, current: &str, next: &str) -> Result<()> {
        let data_key = self.file()?.unwrap(current)?;
        let mut wrapped = self.file()?;
        wrapped.wrap(next, &data_key)?;
        let mut state = self.state();
        let mut file = state.file.clone().ok_or(VaultError::Missing)?;
        file.kdf = wrapped.kdf;
        file.salt = wrapped.salt;
        file.key = wrapped.key;
        self.save(&file)?;
        state.file = Some(file);
        Ok(())
    }

    /// Everything, encrypted with keys of its own. Whoever chooses those can
    /// read the private keys: hence the master password.
    pub fn backup(&self, password: &str, first: &str, second: &str) -> Result<Vec<u8>> {
        let long = |part: &str| part.trim().nfkc().count() >= MIN_PASSWORD;
        if !long(first) || !long(second) || first.trim() == second.trim() {
            return Err(VaultError::WeakBackupKeys);
        }
        let vault = self.file()?;
        let data_key = Zeroizing::new(BASE64.encode(&vault.unwrap(password)?[..]));
        let plain = Zeroizing::new(serde_json::to_vec(&Packed { vault, data_key }).expect("plain data serializes"));
        let salt = BASE64.encode(random::<16>());
        let key = derive(&join_keys(first, second), &salt, KDF)?;
        let contents = seal(&key, &plain, &associated("backup", KDF, &salt));
        Ok(serde_json::to_vec_pretty(&Backup { backup: 1, kdf: KDF, salt, contents }).expect("plain data serializes"))
    }

    /// Take over a backup, and open it. What was here before stays next to it
    /// in a file of its own; returns its name.
    pub fn restore(&self, backup: &[u8], opener: &Opener) -> Result<Option<String>> {
        let (file, data_key) = open_backup(backup, opener)?;
        let contents = file.contents(&data_key)?;
        let mut state = self.state();
        let kept = match std::fs::read(&self.path) {
            Ok(before) => {
                let name = format!("vault.{}.json", stamp());
                write_atomic(&self.path.with_file_name(&name), &before).map_err(|_| VaultError::Write)?;
                Some(name)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) => return Err(VaultError::Write),
        };
        self.save(&file)?;
        *state = State { file: Some(file), ..State::default() };
        state.opened(data_key, contents);
        Ok(kept)
    }

    pub fn read<T>(&self, read: impl FnOnce(&Contents) -> T) -> Result<T> {
        self.state().open.as_ref().map(|open| read(&open.contents)).ok_or(VaultError::Locked)
    }

    /// Change the contents. Nothing changes when `edit` or the write fails.
    pub fn update<T, E: From<VaultError>>(&self, edit: impl FnOnce(&mut Contents) -> std::result::Result<T, E>) -> std::result::Result<T, E> {
        let mut state = self.state();
        let State { file, open, .. } = &mut *state;
        let (Some(file), Some(open)) = (file, open) else { return Err(VaultError::Locked.into()) };
        let mut draft = open.contents.clone();
        let value = edit(&mut draft)?;
        let mut next = file.clone();
        next.set_contents(&open.data_key, &draft);
        self.save(&next)?;
        *file = next;
        open.contents = draft;
        Ok(value)
    }
}

/// A random bearer token.
pub fn new_token() -> Zeroizing<String> {
    Zeroizing::new(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(random::<32>()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vault(dir: &tempfile::TempDir) -> Vault {
        Vault::load(dir.path().join("vault.json"))
    }

    fn contents() -> Contents {
        Contents { token: Zeroizing::new("the-token-in-the-vault".into()), ..Contents::default() }
    }

    #[test]
    fn opens_only_with_the_password_and_never_stores_plain_text() {
        let dir = tempfile::tempdir().unwrap();
        let first = vault(&dir);
        assert!(!first.exists());
        assert_eq!(first.unlock("whatever1"), Err(VaultError::Missing));
        assert_eq!(first.create("short", contents()), Err(VaultError::WeakPassword));
        first.create("correct horse", contents()).unwrap();
        assert_eq!(first.create("correct horse", contents()), Err(VaultError::Exists));
        let stored = std::fs::read_to_string(dir.path().join("vault.json")).unwrap();
        assert!(!stored.contains("the-token-in-the-vault"));

        let again = vault(&dir);
        assert!(again.exists() && !again.is_unlocked());
        assert!(again.read(|_| ()).is_err());
        assert_eq!(again.unlock("wrong password"), Err(VaultError::BadPassword));
        again.unlock("correct horse").unwrap();
        assert_eq!(again.read(|c| c.token.to_string()).unwrap(), "the-token-in-the-vault");
        again.lock();
        assert_eq!(again.read(|_| ()), Err(VaultError::Locked));
    }

    #[test]
    fn a_failed_edit_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let vault = vault(&dir);
        vault.create("correct horse", contents()).unwrap();
        let before = std::fs::read(dir.path().join("vault.json")).unwrap();
        let failed: std::result::Result<(), VaultError> = vault.update(|draft| {
            draft.token = Zeroizing::new("changed".into());
            Err(VaultError::Corrupt)
        });
        assert!(failed.is_err());
        assert_eq!(vault.read(|c| c.token.to_string()).unwrap(), "the-token-in-the-vault");
        assert_eq!(std::fs::read(dir.path().join("vault.json")).unwrap(), before);
    }

    #[test]
    fn changing_the_password_keeps_the_contents() {
        let dir = tempfile::tempdir().unwrap();
        let first = vault(&dir);
        first.create("correct horse", contents()).unwrap();
        assert_eq!(first.change_password("wrong password", "another one"), Err(VaultError::BadPassword));
        first.change_password("correct horse", "another one").unwrap();
        first.update(|draft| -> Result<()> { draft.settings.approval = ApprovalMode::Off; Ok(()) }).unwrap();
        let again = vault(&dir);
        assert_eq!(again.verify("correct horse"), Err(VaultError::BadPassword));
        again.unlock("another one").unwrap();
        assert_eq!(again.read(|c| c.settings.approval).unwrap(), ApprovalMode::Off);
    }

    #[test]
    fn a_mode_that_is_gone_still_asks() {
        let settings: Settings = serde_json::from_str(r#"{"approval":"once","grantMinutes":480}"#).unwrap();
        assert_eq!((settings.approval, settings.grant_minutes), (ApprovalMode::Ask, 480));
        assert!(serde_json::to_string(&settings).unwrap().contains(r#""approval":"ask""#));
    }

    #[test]
    fn a_pin_opens_the_vault_again_until_the_app_ends() {
        let dir = tempfile::tempdir().unwrap();
        let first = vault(&dir);
        first.create("correct horse", contents()).unwrap();
        assert_eq!((first.pin_digits(), first.unlock_pin("1234")), (None, Err(VaultError::PinOff)));
        assert_eq!(first.set_pin("wrong password", "1234"), Err(VaultError::BadPassword));
        for weak in ["", "123", "12345", "12a4", "1234567", "１２３４"] {
            assert_eq!(first.set_pin("correct horse", weak), Err(VaultError::WeakPin), "{weak}");
        }
        first.set_pin("correct horse", "482913").unwrap();
        first.lock();
        assert_eq!(first.pin_digits(), Some(6));
        assert_eq!(first.unlock_pin("482914"), Err(VaultError::BadPin(4)));
        first.unlock_pin("482913").unwrap();
        assert_eq!(first.read(|c| c.token.to_string()).unwrap(), "the-token-in-the-vault");
        // Another master password leaves the PIN as it is.
        first.change_password("correct horse", "another one").unwrap();
        first.verify_pin("482913").unwrap();
        // The PIN is enough for another PIN, and that one opens the same vault.
        assert_eq!(first.change_pin("000000", "1111"), Err(VaultError::BadPin(4)));
        first.change_pin("482913", "1357").unwrap();
        first.lock();
        assert_eq!(first.unlock_pin("482913"), Err(VaultError::BadPin(4)));
        first.unlock_pin("1357").unwrap();
        first.change_pin("1357", "482913").unwrap();

        // The file says nothing about it: a new run needs the master password.
        let again = vault(&dir);
        assert_eq!((again.pin_digits(), again.unlock_pin("482913")), (None, Err(VaultError::PinOff)));
        again.unlock("another one").unwrap();
        // Too many wrong ones, and the right one does not help either.
        for left in (1..PIN_TRIES).rev() {
            assert_eq!(again.verify_pin("000000"), Err(VaultError::BadPin(left)));
        }
        assert_eq!(again.verify_pin("000000"), Err(VaultError::PinOff));
        assert_eq!((again.pin_digits(), again.verify_pin("482913")), (None, Err(VaultError::PinOff)));
        again.lock();
        assert_eq!(again.unlock_pin("482913"), Err(VaultError::PinOff));
        again.unlock("another one").unwrap();
        again.verify_pin("482913").unwrap();
        again.clear_pin().unwrap();
        assert_eq!(again.verify_pin("482913"), Err(VaultError::PinOff));
    }

    #[test]
    fn a_backup_opens_with_its_two_keys_only() {
        let (dir, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let first = vault(&dir);
        first.create("correct horse", contents()).unwrap();
        first.set_pin("correct horse", "4829").unwrap();
        let (a, b) = new_backup_keys();
        assert!(a.len() == 23 && b.len() == 23 && a != b);
        assert_eq!(first.backup("wrong password", &a, &b).err(), Some(VaultError::BadPassword));
        for (a, b) in [("short", b.as_str()), (a.as_str(), "       x"), (a.as_str(), a.as_str())] {
            assert_eq!(first.backup("correct horse", a, b).err(), Some(VaultError::WeakBackupKeys));
        }
        let bytes = first.backup("correct horse", &a, &b).unwrap();
        assert_eq!(backup_has_keys(&bytes), Ok(true));
        assert_eq!(backup_has_keys(b"{}"), Err(VaultError::NotBackup));

        let keys = |a: &str, b: &str| Opener::Keys(Zeroizing::new(a.into()), Zeroizing::new(b.into()));
        let next = vault(&other);
        assert_eq!(next.restore(&bytes, &keys(&a, "not the other one")), Err(VaultError::BadBackupKeys));
        // The master password is no way around them.
        assert_eq!(next.restore(&bytes, &Opener::Password(Zeroizing::new("correct horse".into()))), Err(VaultError::NotBackup));
        next.restore(&bytes, &keys(&format!(" {}\n", b.as_str()), &a)).unwrap();
        assert_eq!(next.read(|c| c.token.to_string()).unwrap(), "the-token-in-the-vault");
        // From then on it is the vault it was.
        next.lock();
        next.unlock_pin("4829").unwrap();
        next.lock();
        next.unlock("correct horse").unwrap();

        // What 0.2 exported was the vault itself.
        let old = std::fs::read(dir.path().join("vault.json")).unwrap();
        assert_eq!(backup_has_keys(&old), Ok(false));
        next.restore(&old, &Opener::Password(Zeroizing::new("correct horse".into()))).unwrap();
        assert_eq!(next.restore(&old, &keys(&a, &b)), Err(VaultError::NotBackup));
    }

    #[test]
    fn a_tampered_file_does_not_open() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vault.json");
        vault(&dir).create("correct horse", contents()).unwrap();
        let mut file: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        file["kdf"]["passes"] = 1.into();
        std::fs::write(&path, file.to_string()).unwrap();
        assert_eq!(vault(&dir).unlock("correct horse"), Err(VaultError::BadPassword));
        file["kdf"]["memory"] = 4_000_000_000u32.into();
        std::fs::write(&path, file.to_string()).unwrap();
        assert_eq!(vault(&dir).unlock("correct horse"), Err(VaultError::Corrupt));

        // An unreadable file is reported, and never replaced by a new vault.
        std::fs::write(&path, "{").unwrap();
        let broken = vault(&dir);
        assert!(broken.exists() && broken.is_corrupt());
        assert_eq!(broken.create("correct horse", contents()), Err(VaultError::Exists));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{");
    }

    #[test]
    fn the_same_password_composed_differently_opens_it() {
        let dir = tempfile::tempdir().unwrap();
        vault(&dir).create("caf\u{e9} password", contents()).unwrap();
        vault(&dir).unlock("cafe\u{301} password").unwrap();
    }
}
