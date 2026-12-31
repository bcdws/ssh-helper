//! What the window can ask for, and what it shows.
//!
//! The window sends `{id, method, params}` and gets `{id, result}` or
//! `{id, error: {code, message}}`. Everything it displays comes in one
//! `{event: "state", data}` message, sent again whenever it changed. What an
//! open terminal shows comes in `{event: "terminal", data}` messages.

use crate::core::Core;
use crate::errors::Code;
use crate::hostkey::fingerprint_of;
use crate::install::{self, InstallError, Order};
use crate::keys::{self, KeyError, NewKind};
use crate::mcp::{Mcp, hash_token};
use crate::pool::lock;
use crate::sshconfig::{self, Found, Home};
use crate::terminal::{self, End};
use crate::vault::{ApprovalMode, AuthKind, Contents, Host, Key, Opener, Site, VaultError, backup_has_keys, new_backup_keys, new_token, write_atomic, write_json};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use zeroize::Zeroizing;

pub const DEFAULT_PORT: u16 = 7319;
/// Minutes "do not ask again" lasts at most.
const GRANT_MAX: u32 = 480;
const KEY_FILE_MAX: u64 = 64 * 1024;
const BACKUP_MAX: u64 = 64 * 1024 * 1024;

#[derive(Debug, PartialEq)]
pub struct UiError {
    pub code: String,
    pub message: String,
}

type Result<T> = std::result::Result<T, UiError>;

fn wrong(code: &str, message: impl Into<String>) -> UiError {
    UiError { code: code.into(), message: message.into() }
}

impl From<VaultError> for UiError {
    fn from(error: VaultError) -> Self {
        wrong(error.code(), error.to_string())
    }
}

impl From<KeyError> for UiError {
    fn from(error: KeyError) -> Self {
        wrong(error.code(), error.to_string())
    }
}

impl From<InstallError> for UiError {
    fn from(error: InstallError) -> Self {
        let code = match error {
            InstallError::Exists(_) => "file",
            InstallError::Changed => "changed",
            InstallError::Read(_) | InstallError::Write(_) => "install",
        };
        wrong(code, error.to_string())
    }
}

/// Why a host cannot be reached, for the user.
fn explain(code: Code) -> &'static str {
    match code {
        Code::ConnectTimeout => "连接超时：网络不通，或者被防火墙拦截",
        Code::ConnectionRefused => "连接被拒绝：这个地址和端口上没有 SSH 服务",
        Code::ClosedBeforeHandshake => "服务器在握手前断开了连接，可能限制了这台电脑的访问",
        Code::HostUnreachable => "找不到这台主机，请检查地址和网络",
        Code::AuthFailed => "登录被拒绝，请检查用户名和密钥或密码",
        Code::KeyUnusable => "登录凭据不可用，请检查这台主机选择的密钥或密码",
        Code::HostKeyMismatch => "主机指纹与已信任的不一致",
        Code::TransportLost => "连接已断开",
        _ => "连接失败",
    }
}

/// The settings readable while the vault is locked. No secret goes in here.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Local {
    port: u16,
    token_hash: String,
}

impl Default for Local {
    fn default() -> Self {
        Local { port: DEFAULT_PORT, token_hash: String::new() }
    }
}

#[derive(Default)]
struct Server {
    task: Option<tokio::task::JoinHandle<()>>,
    error: Option<String>,
}

pub struct Service {
    pub core: Arc<Core>,
    pub mcp: Arc<Mcp>,
    local: Mutex<Local>,
    server: tokio::sync::Mutex<()>,
    running: Mutex<Server>,
    scanned: Mutex<Vec<Line>>,
    /// The home directories last shown to the user.
    places: Mutex<Vec<Home>>,
    /// Tests set their own; the user's are looked up each time.
    pub homes: Mutex<Option<Vec<Home>>>,
}

/// Where to put a key, and as what.
#[derive(Deserialize)]
struct InstallForm {
    id: String,
    place: usize,
    file: String,
    #[serde(default)]
    sites: String,
    /// The addition to the SSH config the user saw.
    #[serde(default)]
    config: String,
    #[serde(flatten)]
    proof: Proof,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HostForm {
    id: Option<String>,
    alias: String,
    host: String,
    port: u16,
    user: String,
    auth: AuthKind,
    key_id: Option<String>,
    jump_id: Option<String>,
    #[serde(default)]
    remark: String,
    #[serde(default)]
    hidden: bool,
    /// Empty or missing keeps the saved one.
    #[serde(default)]
    password: Option<Zeroizing<String>>,
}

/// The master password, or the PIN: enough for all but a backup and another
/// master password.
#[derive(Default, Deserialize)]
struct Proof {
    password: Option<Zeroizing<String>>,
    pin: Option<Zeroizing<String>>,
}

fn parse<T: DeserializeOwned>(params: Value) -> Result<T> {
    serde_json::from_value(params).map_err(|_| wrong("invalid", "请求格式不正确"))
}

/// The parameters of a request by name, for a form only one request has.
macro_rules! form {
    ($params:expr, $($(#[$rule:meta])* $name:ident: $kind:ty),+) => {{
        #[derive(Deserialize)]
        struct Form {
            $($(#[$rule])* $name: $kind),+
        }
        parse::<Form>($params)?
    }};
}

/// Deriving a key takes a while and must not hold up everything else.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    tokio::task::spawn_blocking(work).await.expect("the work does not panic")
}

fn host_in<'a>(contents: &'a mut Contents, id: &str) -> Result<&'a mut Host> {
    contents.hosts.iter_mut().find(|host| host.id == id).ok_or_else(|| wrong("missing", "这台主机已经不存在"))
}

fn key_in<'a>(contents: &'a mut Contents, id: &str) -> Result<&'a mut Key> {
    contents.keys.iter_mut().find(|key| key.id == id).ok_or_else(|| wrong("missing", "这个密钥已经不存在"))
}

fn alias_of<'a>(contents: &'a Contents, id: &str) -> &'a str {
    contents.hosts.iter().find(|host| host.id == id).map_or("", |host| host.alias.as_str())
}

fn check_host(contents: &Contents, id: &str, form: &HostForm) -> Result<()> {
    let odd = |text: &str| text.is_empty() || text.chars().any(|c| c.is_whitespace() || c.is_control());
    if odd(&form.alias) || form.alias.chars().count() > 64 {
        return Err(wrong("alias", "别名不能为空，不能包含空格"));
    }
    if contents.hosts.iter().any(|host| host.id != id && host.alias.eq_ignore_ascii_case(&form.alias)) {
        return Err(wrong("alias", "已经有一台主机使用这个别名"));
    }
    if odd(&form.host) {
        return Err(wrong("host", "请填写主机地址"));
    }
    if form.port == 0 {
        return Err(wrong("port", "端口需要在 1 到 65535 之间"));
    }
    if odd(&form.user) {
        return Err(wrong("user", "请填写用户名"));
    }
    if form.auth == AuthKind::Key && !contents.keys.iter().any(|key| Some(&key.id) == form.key_id.as_ref()) {
        return Err(wrong("key", "请选择一个密钥"));
    }
    let new_password = form.password.as_ref().is_some_and(|password| !password.is_empty());
    if form.auth == AuthKind::Password && !new_password && !contents.passwords.contains_key(id) {
        return Err(wrong("password", "请输入登录密码"));
    }
    // Follow the jump hosts: they must exist, and not lead back here.
    let mut next = form.jump_id.clone();
    let mut hops = 0;
    while let Some(jump) = next {
        hops += 1;
        let Some(host) = contents.hosts.iter().find(|host| host.id == jump && jump != id) else {
            return Err(wrong("jump", "跳板机不存在，或者绕回了这台主机"));
        };
        if hops > 4 {
            return Err(wrong("jump", "跳板机最多 4 级"));
        }
        next = host.jump_id.clone();
    }
    Ok(())
}

/// A file of at most `max` bytes; a longer one is something else than was asked for.
fn read_file<T>(path: &Path, max: u64, code: &str, other: impl Into<UiError>, read: fn(&Path) -> std::io::Result<T>) -> Result<T> {
    let unreadable = |_| wrong(code, "无法读取这个文件");
    if std::fs::metadata(path).map_err(unreadable)?.len() > max {
        return Err(other.into());
    }
    read(path).map_err(unreadable)
}

fn read_backup(path: &Path) -> Result<Vec<u8>> {
    read_file(path, BACKUP_MAX, "backup_file", VaultError::NotBackup, |path| std::fs::read(path))
}

fn read_key_file(path: &Path) -> Result<Zeroizing<String>> {
    read_file(path, KEY_FILE_MAX, "key_file", KeyError::Unreadable, |path| std::fs::read_to_string(path).map(Zeroizing::new))
}

/// One line of the import list: a host, or a key with every place that names it.
type Line = Vec<Found>;

/// The list to choose from, and the fingerprint of each key that could be read.
/// The same key in two configs, or for two sites, is one line.
fn import_lines(found: Vec<Found>) -> Vec<(Line, Option<String>)> {
    let mut lines: Vec<(Line, Option<String>)> = Vec::new();
    // What a key is known by: its fingerprint, or its text when a passphrase hides that.
    let mut marks: Vec<Option<Zeroizing<String>>> = Vec::new();
    for one in found {
        let text = one.identity.as_ref().filter(|_| one.site).and_then(|path| read_key_file(path).ok());
        let print = text.as_ref().and_then(|text| keys::parse(text, None).ok()).map(|key| keys::fingerprint(key.public_key()));
        let mark = print.clone().map(Zeroizing::new).or(text);
        match marks.iter().position(|other| mark.is_some() && *other == mark) {
            Some(at) => lines[at].0.push(one),
            None => {
                lines.push((vec![one], print));
                marks.push(mark);
            }
        }
    }
    lines
}

/// Each name once, in the order found.
fn joined<'a>(names: impl Iterator<Item = &'a String>) -> String {
    let mut once: Vec<&str> = Vec::new();
    for name in names {
        if !once.iter().any(|known| known.eq_ignore_ascii_case(name)) {
            once.push(name);
        }
    }
    once.join("、")
}

/// Add a site unless one of that name is there already.
fn add_site(sites: &mut Vec<Site>, site: Site) {
    if !sites.iter().any(|known| known.alias.eq_ignore_ascii_case(&site.alias)) {
        sites.push(site);
    }
}

/// Add a key unless the same one is there already; returns its id.
fn add_key(contents: &mut Contents, key: Key) -> String {
    if let Some(same) = contents.keys.iter_mut().find(|other| other.fingerprint == key.fingerprint) {
        same.file = same.file.take().or(key.file);
        key.sites.into_iter().for_each(|site| add_site(&mut same.sites, site));
        return same.id.clone();
    }
    let id = key.id.clone();
    contents.keys.push(key);
    id
}

fn file_name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// A name that is safe in a path and in an SSH config, and is not one ssh uses.
fn check_file(name: &str) -> Result<()> {
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-');
    let taken = ["config", "known_hosts", "authorized_keys", "environment", "rc"].iter().any(|used| name.eq_ignore_ascii_case(used));
    if name.is_empty() || name.len() > 100 || !name.chars().all(plain) || name.starts_with(['.', '-']) || name.ends_with('.') || taken || name.to_lowercase().ends_with(".pub") {
        return Err(wrong("file", "文件名只能用字母、数字和 . _ -，也不能是 config 这类 ssh 自己的文件"));
    }
    Ok(())
}

/// The sites typed, with the address and port known for them.
fn read_sites(text: &str, known: &[Site]) -> Result<Vec<Site>> {
    let mut sites: Vec<Site> = Vec::new();
    for alias in text.split(|c: char| c.is_whitespace() || matches!(c, ',' | '，' | '、')).filter(|alias| !alias.is_empty()) {
        let plain = |text: &str| !text.starts_with('-') && text.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
        let site = known.iter().find(|site| site.alias.eq_ignore_ascii_case(alias)).cloned();
        let site = site.unwrap_or_else(|| Site { alias: alias.into(), host: alias.into(), port: 22 });
        if !plain(&site.alias) || !plain(&site.host) {
            return Err(wrong("sites", "只填网站的域名，例如 github.com"));
        }
        add_site(&mut sites, site);
    }
    Ok(sites)
}

impl Service {
    pub fn new(dir: PathBuf, known_hosts: Option<PathBuf>) -> Arc<Self> {
        let local: Local = std::fs::read(dir.join("settings.json")).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
        let core = Core::new(dir, known_hosts);
        Arc::new(Service {
            mcp: Mcp::new(core.clone(), local.token_hash.clone()),
            core,
            local: Mutex::new(local),
            server: Default::default(),
            running: Default::default(),
            scanned: Default::default(),
            places: Default::default(),
            homes: Default::default(),
        })
    }

    fn save_local(&self, edit: impl FnOnce(&mut Local)) -> Result<()> {
        let mut local = lock(&self.local);
        let mut next = local.clone();
        edit(&mut next);
        write_json(&self.core.dir.join("settings.json"), &next).map_err(|_| wrong("write_failed", "无法写入设置文件"))?;
        *local = next;
        Ok(())
    }

    /// (Re)start the MCP server on the configured port.
    pub async fn listen(&self) {
        let _turn = self.server.lock().await;
        let old = lock(&self.running).task.take();
        if let Some(task) = old {
            task.abort();
            let _ = task.await;
        }
        let port = lock(&self.local).port;
        let started = self.mcp.listen(port).await;
        *lock(&self.running) = match started {
            Ok((_, task)) => Server { task: Some(task), error: None },
            Err(error) if error.kind() == std::io::ErrorKind::AddrInUse => Server { task: None, error: Some(format!("端口 {port} 已被其他程序占用")) },
            Err(_) => Server { task: None, error: Some(format!("无法监听端口 {port}")) },
        };
        self.core.changed.notify_one();
    }

    /// The token in the vault decides: a changed file must not let anyone in.
    fn check_token(&self) -> Result<()> {
        let hash = hash_token(&self.core.vault.read(|contents| contents.token.clone())?);
        if lock(&self.local).token_hash != hash {
            self.save_local(|local| local.token_hash = hash.clone())?;
            self.mcp.set_token_hash(hash);
        }
        Ok(())
    }

    /// Housekeeping, every few seconds.
    pub fn tick(&self) {
        let minutes = self.core.vault.read(|contents| contents.settings.auto_lock_minutes).unwrap_or(0);
        if minutes > 0 && self.core.pool.running() == 0 && self.core.idle() > Duration::from_secs(u64::from(minutes) * 60) {
            self.core.lock();
        } else if self.core.vault.is_unlocked() {
            // A call may have started waiting just as the vault was opened.
            self.core.approvals.unlocked();
        }
    }

    pub fn state(&self) -> Value {
        let vault = &self.core.vault;
        let mut state = json!({
            "vault": if vault.is_corrupt() { "corrupt" } else if !vault.exists() { "missing" } else if vault.is_unlocked() { "open" } else { "locked" },
            "server": {
                "port": lock(&self.local).port,
                "running": lock(&self.running).task.is_some(),
                "error": lock(&self.running).error.clone(),
                "clients": self.mcp.clients(),
                "tools": crate::tools::shown(),
            },
            "approvals": self.core.approvals.list(),
            "pinDigits": vault.pin_digits(),
            "chip": vault.has_chip(),
            "hosts": [],
            "keys": [],
            "pinSet": false,
            "settings": null,
            "activity": [],
        });
        let _ = vault.read(|contents| {
            state["hosts"] = contents.hosts.iter().map(|host| self.show_host(contents, host)).collect();
            state["keys"] = contents
                .keys
                .iter()
                .map(|key| {
                    let used: Vec<&str> = contents.hosts.iter().filter(|host| host.key_id.as_ref() == Some(&key.id)).map(|host| host.alias.as_str()).collect();
                    json!({ "id": key.id, "name": key.name, "type": key.kind, "fingerprint": key.fingerprint, "publicKey": key.public_key, "createdAt": key.created_at, "usedBy": used,
                        "file": key.file, "sites": key.sites.iter().map(|site| site.alias.as_str()).collect::<Vec<_>>() })
                })
                .collect();
            state["pinSet"] = json!(contents.pin.is_some());
            state["settings"] = json!(contents.settings);
            state["activity"] = json!(self.core.activity.list());
        });
        state
    }

    fn show_host(&self, contents: &Contents, host: &Host) -> Value {
        let mut shown = json!(host);
        shown["hostKey"] = json!(host.host_key.as_deref().and_then(fingerprint_of));
        shown["hasPassword"] = json!(contents.passwords.contains_key(&host.id));
        let status = self.core.pool.status(&host.id);
        shown["state"] = json!(status.as_ref().map_or("idle", |status| status.state));
        shown["running"] = json!(status.as_ref().map_or(0, |status| status.running));
        shown["error"] = json!(status.as_ref().filter(|status| status.state == "down").and_then(|status| status.last_code).map(explain));
        shown["offered"] = json!(status.and_then(|status| status.offered).map(|offered| json!({
            "alias": alias_of(contents, &offered.host_id),
            "fingerprint": fingerprint_of(&offered.offered),
            "expected": offered.expected.iter().filter_map(|key| fingerprint_of(key)).collect::<Vec<_>>(),
        })));
        shown
    }

    pub async fn handle(self: &Arc<Self>, method: &str, params: Value) -> Result<Value> {
        self.core.touch();
        let done = self.dispatch(method, params).await;
        self.core.changed.notify_one();
        done
    }

    /// What the window says about an open terminal. It gets no answer, and is
    /// done at once: keys have to arrive in the order they were typed. False
    /// when it is something else.
    pub fn note(&self, method: &str, params: &Value) -> bool {
        let terminals = &self.core.terminals;
        let id = params["term"].as_u64().unwrap_or(0);
        let size = |name: &str| params[name].as_u64().map_or(1, |value| value.clamp(1, 1000) as u32);
        match method {
            "term.input" => {
                self.core.touch();
                terminals.input(id, params["text"].as_str().unwrap_or(""));
            }
            "term.size" => terminals.resize(id, size("cols"), size("rows")),
            "term.taken" => terminals.taken(id),
            "term.close" => terminals.close(id),
            _ => return false,
        }
        true
    }

    async fn dispatch(self: &Arc<Self>, method: &str, params: Value) -> Result<Value> {
        let core = self.core.clone();
        match method {
            "vault.create" => {
                let form = form!(params, password: Zeroizing<String>);
                blocking(move || core.vault.create(&form.password, Contents { token: new_token(), ..Contents::default() })).await?;
                self.check_token()?;
            }
            "vault.unlock" => {
                let form: Proof = parse(params)?;
                let given = form.pin.clone();
                blocking(move || match (&form.password, &form.pin) {
                    (_, Some(pin)) => core.vault.unlock_pin(pin),
                    (Some(password), None) => core.vault.unlock(password),
                    (None, None) => Err(VaultError::BadPassword),
                })
                .await?;
                self.keep_pin(given);
                self.check_token()?;
                self.core.approvals.unlocked();
            }
            "vault.lock" => core.lock(),
            "vault.changePassword" => {
                let form = form!(params, current: Zeroizing<String>, next: Zeroizing<String>);
                blocking(move || core.vault.change_password(&form.current, &form.next)).await?;
            }
            "vault.setPin" => {
                // `current` is the PIN there is, in place of the password.
                let form = form!(params, password: Option<Zeroizing<String>>, current: Option<Zeroizing<String>>, pin: Zeroizing<String>);
                let given = form.pin.clone();
                blocking(move || match (&form.current, &form.password) {
                    (Some(current), _) => core.vault.change_pin(current, &form.pin),
                    (None, Some(password)) => core.vault.set_pin(password, &form.pin),
                    (None, None) => Err(VaultError::BadPassword),
                })
                .await?;
                self.keep_pin(Some(given));
            }
            "vault.clearPin" => core.vault.clear_pin()?,
            "host.save" => return self.save_host(parse(params)?),
            "host.delete" => {
                let id = form!(params, id: String).id;
                core.vault.update(|contents| {
                    if let Some(user) = contents.hosts.iter().find(|host| host.jump_id.as_ref() == Some(&id)) {
                        return Err(wrong("in_use", format!("主机 {} 还在用它作跳板机", user.alias)));
                    }
                    contents.hosts.retain(|host| host.id != id);
                    contents.passwords.remove(&id);
                    Ok(())
                })?;
                core.pool.close(&id);
            }
            "host.test" => {
                let id = form!(params, id: String).id;
                let target = core.vault.read(|contents| contents.hosts.iter().find(|host| host.id == id).map(|host| core.target(contents, host)))?;
                let target = target.ok_or_else(|| wrong("missing", "这台主机已经不存在"))?;
                core.changed.notify_one();
                let took = core.pool.connection(target).connect().await.map_err(|failure| wrong(failure.code.as_str(), explain(failure.code)))?;
                return Ok(json!({ "ms": took.as_millis() as u64 }));
            }
            "term.open" => {
                let form = form!(params, term: u64, id: String, cols: u32, rows: u32);
                let session = core.terminals.reserve(form.term).ok_or_else(|| wrong("too_many", format!("最多同时打开 {} 个终端", terminal::MOST)))?;
                let found = core.vault.read(|contents| {
                    contents.hosts.iter().find(|host| host.id == form.id).map(|host| (host.alias.clone(), core.target(contents, host)))
                })?;
                let (alias, target) = found.ok_or_else(|| wrong("missing", "这台主机已经不存在"))?;
                core.changed.notify_one();
                let event = core.activity.start("你", &alias, "terminal", "打开终端");
                core.activity.running(event);
                match core.pool.connection(target).shell(form.cols.clamp(1, 1000), form.rows.clamp(1, 1000)).await {
                    Ok(channel) => {
                        tokio::spawn(async move {
                            let detail = if session.run(channel).await == End::Lost { explain(Code::TransportLost) } else { "" };
                            core.activity.end(event, "ok", detail);
                        });
                    }
                    Err(failure) => {
                        let reason = if failure.code == Code::Error { "服务器没有允许打开终端" } else { explain(failure.code) };
                        core.activity.end(event, failure.code.as_str(), reason);
                        return Err(wrong(failure.code.as_str(), reason));
                    }
                }
            }
            "host.disconnect" => core.pool.close(&form!(params, id: String).id),
            "host.hide" => {
                let form = form!(params, id: String, hidden: bool);
                core.vault.update(|contents| host_in(contents, &form.id).map(|host| host.hidden = form.hidden))?;
                // Shown again later, it is asked about again.
                core.approvals.revoke(&form.id);
            }
            "host.trust" => {
                // The fingerprint is the one the user saw.
                let form = form!(params, id: String, fingerprint: String);
                let offered = core.pool.status(&form.id).and_then(|status| status.offered);
                let offered = offered.filter(|offered| fingerprint_of(&offered.offered).as_ref() == Some(&form.fingerprint));
                let offered = offered.ok_or_else(|| wrong("changed", "指纹又变了，请重新测试连接"))?;
                core.vault.edit(|contents| {
                    if let Ok(host) = host_in(contents, &offered.host_id) {
                        host.host_key = Some(offered.offered.clone());
                    }
                })?;
                core.pool.close(&form.id);
                core.pool.close(&offered.host_id);
            }
            "key.import" => {
                let form = form!(params, name: String, text: Option<Zeroizing<String>>, path: Option<PathBuf>, passphrase: Option<Zeroizing<String>>, #[serde(default)] sites: String);
                let sites = read_sites(&form.sites, &[])?;
                let file = form.path.as_deref().filter(|_| form.text.as_ref().is_none_or(|text| text.trim().is_empty())).map(file_name);
                let key = blocking(move || {
                    let text = match (form.text, form.path) {
                        (Some(text), _) if !text.trim().is_empty() => text,
                        (_, Some(path)) => read_key_file(&path)?,
                        _ => return Err(KeyError::Unreadable.into()),
                    };
                    let name = if form.name.trim().is_empty() { "未命名密钥" } else { form.name.trim() };
                    let key = keys::import(name, &text, form.passphrase.as_ref().map(|value| value.as_str()))?;
                    Ok::<_, UiError>(Key { file, sites, ..key })
                })
                .await?;
                let id = core.vault.update(|contents| {
                    if let Some(same) = contents.keys.iter().find(|other| other.fingerprint == key.fingerprint) {
                        return Err(wrong("exists", format!("这个密钥已经保存过，名称是“{}”", same.name)));
                    }
                    Ok(add_key(contents, key))
                })?;
                return Ok(json!({ "id": id }));
            }
            "key.generate" => {
                let form = form!(params, name: String, #[serde(default)] kind: NewKind);
                let key = blocking(move || {
                    let name = form.name.trim();
                    keys::generate(if name.is_empty() { "ssh-helper" } else { name }, form.kind)
                })
                .await?;
                let id = core.vault.update(|contents| Ok::<_, UiError>(add_key(contents, key)))?;
                return Ok(json!({ "id": id }));
            }
            "key.rename" => {
                let form = form!(params, id: String, name: String);
                let name = form.name.trim();
                if name.is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
                    return Err(wrong("name", "名称不能为空，最多 64 个字"));
                }
                core.vault.update(|contents| key_in(contents, &form.id).map(|key| key.name = name.into()))?;
            }
            "key.delete" => {
                let id = form!(params, id: String).id;
                core.vault.update(|contents| {
                    if let Some(host) = contents.hosts.iter().find(|host| host.key_id.as_ref() == Some(&id)) {
                        return Err(wrong("in_use", format!("主机 {} 还在使用这个密钥", host.alias)));
                    }
                    contents.keys.retain(|key| key.id != id);
                    Ok(())
                })?;
            }
            "key.places" => {
                let homes = self.find_homes().await;
                let shown = homes.iter().enumerate().map(|(index, home)| json!({ "index": index, "source": home.source })).collect();
                *lock(&self.places) = homes;
                return Ok(Value::Array(shown));
            }
            "key.plan" => {
                let form: InstallForm = parse(params)?;
                let service = self.clone();
                return blocking(move || service.with_order(&form, |home, order| Ok(json!(install::plan(home, order).map(|plan| {
                    json!({ "installed": plan.installed, "config": plan.config, "kept": plan.kept })
                })?)))).await;
            }
            "key.install" => {
                let mut form: InstallForm = parse(params)?;
                self.verify(std::mem::take(&mut form.proof)).await?;
                let service = self.clone();
                blocking(move || {
                    let sites = service.with_order(&form, |home, order| {
                        install::install(home, order, &form.config)?;
                        Ok(order.sites.to_vec())
                    })?;
                    // Offered again on the next computer.
                    Ok::<_, UiError>(service.core.vault.edit(|contents| {
                        if let Ok(key) = key_in(contents, &form.id) {
                            (key.file, key.sites) = (Some(form.file.clone()), sites);
                        }
                    })?)
                })
                .await?;
            }
            "backup.keys" => {
                let (first, second) = new_backup_keys();
                return Ok(json!({ "first": *first, "second": *second }));
            }
            "backup.save" => {
                let form = form!(params, path: PathBuf, first: Zeroizing<String>, second: Zeroizing<String>, password: Zeroizing<String>);
                blocking(move || {
                    let bytes = core.vault.backup(&form.password, &form.first, &form.second)?;
                    write_atomic(&form.path, &bytes).map_err(|_| wrong("write_failed", "无法写入这个位置"))
                })
                .await?;
            }
            "backup.look" => {
                let form = form!(params, path: PathBuf);
                let keys = blocking(move || Ok::<_, UiError>(backup_has_keys(&read_backup(&form.path)?)?)).await?;
                return Ok(json!({ "keys": keys }));
            }
            "backup.restore" => {
                let form = form!(params, path: PathBuf, #[serde(default)] first: Zeroizing<String>, #[serde(default)] second: Zeroizing<String>, password: Option<Zeroizing<String>>);
                let kept = blocking(move || {
                    let bytes = read_backup(&form.path)?;
                    let opener = form.password.map_or_else(|| Opener::Keys(form.first, form.second), Opener::Password);
                    core.vault.restore(&bytes, &opener).map_err(UiError::from)
                })
                .await?;
                self.core.drop_open();
                self.check_token()?;
                return Ok(json!({ "kept": kept }));
            }
            "import.scan" => return self.scan().await,
            "import.apply" => {
                let form = form!(params, items: Vec<usize>);
                let service = self.clone();
                return blocking(move || service.import(&form.items)).await;
            }
            "approval.answer" => return self.answer(params).await,
            "activity.clear" => core.activity.clear(),
            "settings.save" => return self.save_settings(params).await,
            "server.port" => {
                let port = params["port"].as_u64().and_then(|port| u16::try_from(port).ok()).filter(|port| *port >= 1024);
                let port = port.ok_or_else(|| wrong("port", "端口需要在 1024 到 65535 之间"))?;
                core.vault.read(|_| ())?;
                self.save_local(|local| local.port = port)?;
                self.listen().await;
            }
            "server.restart" => self.listen().await,
            "token.get" => return Ok(json!({ "token": core.vault.read(|contents| contents.token.to_string())? })),
            "token.reset" => {
                core.vault.edit(|contents| contents.token = new_token())?;
                self.check_token()?;
            }
            _ => return Err(wrong("invalid", "未知的请求")),
        }
        Ok(json!({}))
    }

    fn save_host(&self, form: HostForm) -> Result<Value> {
        let (id, changed) = self.core.vault.update(|contents| {
            let id = form.id.clone().unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
            check_host(contents, &id, &form)?;
            let old = contents.hosts.iter().find(|host| host.id == id).cloned();
            if form.id.is_some() && old.is_none() {
                return Err(wrong("missing", "这台主机已经不存在"));
            }
            match (&form.auth, &form.password) {
                (AuthKind::Password, Some(password)) if !password.is_empty() => drop(contents.passwords.insert(id.clone(), password.clone())),
                (AuthKind::Password, _) => {}
                _ => drop(contents.passwords.remove(&id)),
            }
            // Another address is another machine: its key is not known yet.
            let same_place = old.as_ref().is_some_and(|old| old.host == form.host && old.port == form.port);
            let host = Host {
                id: id.clone(),
                alias: form.alias.clone(),
                host: form.host.clone(),
                port: form.port,
                user: form.user.clone(),
                auth: form.auth,
                key_id: form.key_id.clone().filter(|_| form.auth == AuthKind::Key),
                jump_id: form.jump_id.clone(),
                remark: form.remark.trim().into(),
                hidden: form.hidden,
                host_key: old.as_ref().filter(|_| same_place).and_then(|old| old.host_key.clone()),
            };
            let new_password = form.password.as_ref().is_some_and(|password| !password.is_empty());
            // Its name and the note say nothing about where it is or how to log in.
            let changed = old.is_some_and(|old| new_password || Host { alias: host.alias.clone(), remark: host.remark.clone(), ..old } != host);
            match contents.hosts.iter_mut().find(|other| other.id == id) {
                Some(other) => *other = host,
                None => contents.hosts.push(host),
            }
            Ok((id, changed))
        })?;
        self.core.pool.rename(&id, &form.alias);
        if changed {
            // The permission given was for the host as it was.
            self.core.approvals.clear_grants();
        }
        Ok(json!({ "id": id }))
    }

    async fn find_homes(&self) -> Vec<Home> {
        let fixed = lock(&self.homes).clone();
        match fixed {
            Some(homes) => homes,
            None => sshconfig::own_home().into_iter().chain(sshconfig::wsl_homes().await).collect(),
        }
    }

    fn key(&self, id: &str) -> Result<Key> {
        let key = self.core.vault.read(|contents| contents.keys.iter().find(|key| key.id == id).cloned())?;
        key.ok_or_else(|| wrong("missing", "这个密钥已经不存在"))
    }

    /// What the form asks for, checked, with the key's text at hand.
    fn with_order<T>(&self, form: &InstallForm, run: impl FnOnce(&Home, &Order) -> Result<T>) -> Result<T> {
        check_file(&form.file)?;
        let home = lock(&self.places).get(form.place).cloned().ok_or_else(|| wrong("place", "请选择安装位置"))?;
        let key = self.key(&form.id)?;
        let sites = read_sites(&form.sites, &key.sites)?;
        let private = keys::file_text(&key)?;
        run(&home, &Order { file: &form.file, private: &private, public: &key.public_key, sites: &sites })
    }

    async fn scan(&self) -> Result<Value> {
        let (hosts, saved) = self.core.vault.read(|contents| {
            let hosts = contents.hosts.clone();
            let saved: Vec<(String, Vec<Site>)> = contents.keys.iter().map(|key| (key.fingerprint.clone(), key.sites.clone())).collect();
            (hosts, saved)
        })?;
        let homes = self.find_homes().await;
        let lines = blocking(move || import_lines(homes.iter().flat_map(sshconfig::scan).collect())).await;
        let all: Vec<Found> = lines.iter().flat_map(|(line, _)| line.clone()).collect();
        let shown = lines
            .iter()
            .enumerate()
            .map(|(index, (line, print))| {
                let first = &line[0];
                let named = hosts.iter().any(|host| host.alias.eq_ignore_ascii_case(&first.alias));
                let renamed = hosts.iter().find(|host| !first.site && !named && sshconfig::is_same(&hosts, host, first, &all)).map(|host| &host.alias);
                let exists = if first.site {
                    // A saved key is still worth importing for a site it is not known for.
                    saved.iter().filter(|(known, _)| Some(known) == print.as_ref()).any(|(_, sites)| {
                        line.iter().all(|found| sites.iter().any(|site| site.alias.eq_ignore_ascii_case(&found.alias)))
                    })
                } else {
                    named || renamed.is_some()
                };
                json!({
                    "index": index, "source": joined(line.iter().map(|found| &found.source)), "alias": joined(line.iter().map(|found| &found.alias)),
                    "host": first.host, "port": first.port, "user": first.user, "jump": first.jump, "proxy": first.proxy, "site": first.site, "exists": exists, "savedAs": renamed,
                })
            })
            .collect();
        *lock(&self.scanned) = lines.into_iter().map(|(line, _)| line).collect();
        Ok(Value::Array(shown))
    }

    fn import(&self, items: &[usize]) -> Result<Value> {
        let scanned = lock(&self.scanned).clone();
        let all: Vec<Found> = scanned.iter().flatten().cloned().collect();
        let chosen: Vec<Line> = items.iter().filter_map(|index| scanned.get(*index).cloned()).collect();
        let mut warnings = Vec::new();
        // Read the files before the vault is held.
        let hosts: Vec<(Found, Option<Key>)> = chosen
            .into_iter()
            .filter_map(|line| {
                let mut sites: Vec<Site> = Vec::new();
                for found in line.iter().filter(|found| found.site) {
                    add_site(&mut sites, Site { alias: found.alias.clone(), host: found.host.clone(), port: found.port });
                }
                let names = joined(line.iter().map(|found| &found.alias));
                let found = line.into_iter().next()?;
                let key = found.identity.as_ref().and_then(|path| {
                    let name = file_name(path);
                    let read = read_key_file(path).and_then(|text| keys::import(&name, &text, None).map_err(UiError::from));
                    let read = read.map(|key| Key { file: Some(name.clone()), sites, ..key });
                    read.map_err(|error| {
                        let why = if error.code == "key_needs_passphrase" { "有口令保护" } else { "无法读取" };
                        warnings.push(format!("{names}：密钥 {name} {why}，请在“密钥”里添加后再选择"));
                    })
                    .ok()
                });
                Some((found, key))
            })
            .collect();
        let (mut added, mut added_keys) = (0, 0);
        self.core.vault.edit(|contents| {
            let mut jumps = Vec::new();
            let mut proxied = Vec::new();
            // Two names chosen together for one machine are both wanted.
            let before = contents.hosts.clone();
            for (found, key) in hosts {
                if found.site {
                    // Only its key is of use here.
                    match key {
                        Some(key) => {
                            add_key(contents, key);
                            added_keys += 1;
                        }
                        None if found.identity.is_none() => warnings.push(format!("{}：没有找到它用的密钥", found.alias)),
                        None => {}
                    }
                    continue;
                }
                if contents.hosts.iter().any(|host| host.alias.eq_ignore_ascii_case(&found.alias)) {
                    warnings.push(format!("{}：别名已存在，已跳过", found.alias));
                    continue;
                }
                if let Some(same) = before.iter().find(|host| sshconfig::is_same(&before, host, &found, &all)) {
                    warnings.push(format!("{}：已导入为 {}，已跳过", found.alias, same.alias));
                    continue;
                }
                let id = uuid::Uuid::new_v4().to_string();
                let agent = found.identity.is_none();
                let key_id = key.map(|key| add_key(contents, key));
                if found.jump.is_some() {
                    jumps.push((id.clone(), found.clone()));
                }
                if found.proxy {
                    proxied.push(found.alias.clone());
                }
                contents.hosts.push(Host {
                    id,
                    alias: found.alias,
                    host: found.host,
                    port: found.port,
                    user: found.user,
                    auth: if agent { AuthKind::Agent } else { AuthKind::Key },
                    key_id,
                    jump_id: None,
                    remark: String::new(),
                    hidden: false,
                    host_key: None,
                });
                added += 1;
            }
            for (id, found) in jumps {
                let through = sshconfig::through(&contents.hosts, &found, &all).filter(|host| host.id != id).map(|host| host.id.clone());
                match through {
                    Some(through) => {
                        if let Ok(host) = host_in(contents, &id) {
                            host.jump_id = Some(through);
                        }
                    }
                    None => warnings.push(format!("{}：跳板机 {} 没有导入，请手动选择", found.alias, found.jump.unwrap_or_default())),
                }
            }
            if !proxied.is_empty() {
                warnings.push(format!("{}：不支持配置里的 ProxyCommand，现在会直接连接原地址。请编辑主机，改成本机转发的地址和端口，或选择跳板机", proxied.join("、")));
            }
        })?;
        Ok(json!({ "added": added, "keys": added_keys, "warnings": warnings }))
    }

    async fn answer(&self, params: Value) -> Result<Value> {
        #[derive(Deserialize)]
        struct Form {
            id: u64,
            approve: bool,
            #[serde(flatten)]
            proof: Proof,
            /// Not to be asked again for as long as the settings say.
            #[serde(default)]
            remember: bool,
        }
        let form: Form = parse(params)?;
        let settings = self.core.vault.read(|contents| contents.settings.clone());
        if form.approve && settings.as_ref().map_err(|error| *error)?.approval == ApprovalMode::Password {
            self.verify(form.proof).await?;
        }
        let grant = settings.ok().filter(|_| form.remember).map(|settings| Duration::from_secs(u64::from(settings.grant_minutes) * 60));
        if self.core.approvals.answer(form.id, form.approve, grant) { Ok(json!({})) } else { Err(wrong("gone", "这个请求已经取消")) }
    }

    /// For the next time the app starts. The user does not wait for the chip.
    fn keep_pin(&self, pin: Option<Zeroizing<String>>) {
        if let Some(pin) = pin.filter(|_| self.core.vault.has_chip()) {
            let core = self.core.clone();
            tokio::task::spawn_blocking(move || core.vault.keep_pin(&pin));
        }
    }

    async fn verify(&self, proof: Proof) -> Result<()> {
        let core = self.core.clone();
        if let Some(pin) = proof.pin {
            let given = pin.clone();
            blocking(move || core.vault.verify_pin(&pin)).await?;
            self.keep_pin(Some(given));
            return Ok(());
        }
        let password = proof.password.filter(|password| !password.is_empty()).ok_or_else(|| wrong("need_password", "请输入主密码"))?;
        Ok(blocking(move || core.vault.verify(&password)).await?)
    }

    async fn save_settings(&self, params: Value) -> Result<Value> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Form {
            approval: Option<ApprovalMode>,
            grant_minutes: Option<u32>,
            auto_lock_minutes: Option<u32>,
            #[serde(flatten)]
            proof: Proof,
        }
        let form: Form = parse(params)?;
        let strictness = |mode: ApprovalMode| match mode {
            ApprovalMode::Off => 0,
            ApprovalMode::Ask => 1,
            ApprovalMode::Password => 2,
        };
        if form.grant_minutes.is_some_and(|minutes| !(1..=GRANT_MAX).contains(&minutes)) {
            return Err(wrong("invalid", "请求格式不正确"));
        }
        let current = self.core.vault.read(|contents| contents.settings.clone())?;
        let looser = form.approval.is_some_and(|mode| strictness(mode) < strictness(current.approval));
        if looser || form.grant_minutes.is_some_and(|minutes| minutes > current.grant_minutes) {
            self.verify(form.proof).await?;
        }
        self.core.vault.edit(|contents| {
            let settings = &mut contents.settings;
            settings.approval = form.approval.unwrap_or(settings.approval);
            settings.grant_minutes = form.grant_minutes.unwrap_or(settings.grant_minutes);
            settings.auto_lock_minutes = form.auto_lock_minutes.unwrap_or(settings.auto_lock_minutes);
        })?;
        self.core.approvals.clear_grants();
        Ok(json!({}))
    }
}
