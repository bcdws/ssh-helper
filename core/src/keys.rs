//! Private keys: reading what the user pastes or imports, and making new ones.

use crate::vault::Key;
use russh::keys::{
    Algorithm, EcdsaCurve, HashAlg, PrivateKey, PublicKey, decode_secret_key,
    ssh_key::{LineEnding, private::RsaKeypair},
};
use serde::Deserialize;
use zeroize::Zeroizing;

#[derive(Debug, PartialEq, Eq, Clone, Copy, thiserror::Error)]
pub enum KeyError {
    #[error("这不是可识别的私钥（支持 OpenSSH、PEM 和 PuTTY 格式）")]
    Unreadable,
    #[error("这是公钥，请提供私钥")]
    Public,
    #[error("这个私钥有口令保护，请输入口令")]
    NeedsPassphrase,
    #[error("私钥口令不正确")]
    BadPassphrase,
    #[error("生成密钥失败")]
    Generate,
}

impl KeyError {
    pub fn code(self) -> &'static str {
        match self {
            KeyError::Unreadable => "key_unreadable",
            KeyError::Public => "key_public",
            KeyError::NeedsPassphrase => "key_needs_passphrase",
            KeyError::BadPassphrase => "key_bad_passphrase",
            KeyError::Generate => "key_generate",
        }
    }
}

/// Whether the text is a private key protected by a passphrase.
pub fn is_encrypted(text: &str) -> bool {
    let text = text.trim();
    if text.starts_with("PuTTY-User-Key-File-") {
        return text.lines().any(|line| line.strip_prefix("Encryption:").is_some_and(|value| value.trim() != "none"));
    }
    if text.contains("BEGIN OPENSSH PRIVATE KEY") {
        return PrivateKey::from_openssh(text).is_ok_and(|key| key.is_encrypted());
    }
    text.contains("BEGIN ENCRYPTED PRIVATE KEY") || text.contains("Proc-Type: 4,ENCRYPTED")
}

/// Read a private key, which must open with the passphrase given.
pub fn parse(text: &str, passphrase: Option<&str>) -> Result<PrivateKey, KeyError> {
    let text = text.trim();
    let passphrase = passphrase.filter(|value| !value.is_empty());
    if text.starts_with("ssh-") || text.starts_with("ecdsa-sha2-") || text.contains("BEGIN PUBLIC KEY") || text.contains("BEGIN SSH2 PUBLIC KEY") {
        return Err(KeyError::Public);
    }
    let encrypted = is_encrypted(text);
    if encrypted && passphrase.is_none() {
        return Err(KeyError::NeedsPassphrase);
    }
    // The decoder compares whole lines; a pasted key may carry CRLF or indents.
    let clean: Zeroizing<String> =
        Zeroizing::new(if text.starts_with("PuTTY") { text.replace("\r\n", "\n") } else { text.lines().map(str::trim).collect::<Vec<_>>().join("\n") });
    let key = decode_secret_key(&clean, if encrypted { passphrase } else { None })
        .map_err(|_| if encrypted { KeyError::BadPassphrase } else { KeyError::Unreadable })?;
    if key.is_encrypted() { Err(KeyError::NeedsPassphrase) } else { Ok(key) }
}

pub fn fingerprint(key: &russh::keys::PublicKey) -> String {
    key.fingerprint(HashAlg::Sha256).to_string()
}

/// Whether `text` is this private key, in whatever format. OpenSSH's says so
/// without the passphrase.
pub fn is_private(text: &str, key: &Key) -> bool {
    let text = text.trim();
    if text == key.private_key.trim() {
        return true;
    }
    let clean = Zeroizing::new(text.lines().map(str::trim).collect::<Vec<_>>().join("\n"));
    let read = PrivateKey::from_openssh(clean.as_str()).ok().or_else(|| parse(text, key.passphrase.as_ref().map(|value| value.as_str())).ok());
    read.is_some_and(|read| fingerprint(read.public_key()) == key.fingerprint)
}

pub fn is_public(text: &str, key: &Key) -> bool {
    PublicKey::from_openssh(text.trim()).is_ok_and(|read| fingerprint(&read) == key.fingerprint)
}

fn record(name: &str, private_key: Zeroizing<String>, passphrase: Option<&str>, key: &PrivateKey) -> Key {
    let mut public = key.public_key().clone();
    public.set_comment(name);
    Key {
        id: uuid::Uuid::new_v4().to_string(),
        name: name.to_string(),
        private_key,
        passphrase: passphrase.map(|value| Zeroizing::new(value.to_string())),
        kind: key.algorithm().as_str().to_string(),
        fingerprint: fingerprint(key.public_key()),
        public_key: public.to_openssh().unwrap_or_default(),
        created_at: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |now| now.as_secs()),
        file: None,
        sites: Vec::new(),
    }
}

pub fn import(name: &str, text: &str, passphrase: Option<&str>) -> Result<Key, KeyError> {
    let key = parse(text, passphrase)?;
    let passphrase = passphrase.filter(|_| is_encrypted(text));
    Ok(record(name, Zeroizing::new(text.trim().to_string()), passphrase, &key))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum NewKind {
    #[default]
    Ed25519,
    Ecdsa256,
    Rsa4096,
    Rsa2048,
}

/// RSA takes seconds.
pub fn generate(name: &str, kind: NewKind) -> Result<Key, KeyError> {
    let mut rng = russh::keys::key::safe_rng();
    let rsa = |rng: &mut _, bits| RsaKeypair::random(rng, bits).map(PrivateKey::from);
    let made = match kind {
        NewKind::Ed25519 => PrivateKey::random(&mut rng, Algorithm::Ed25519),
        NewKind::Ecdsa256 => PrivateKey::random(&mut rng, Algorithm::Ecdsa { curve: EcdsaCurve::NistP256 }),
        NewKind::Rsa4096 => rsa(&mut rng, 4096),
        NewKind::Rsa2048 => rsa(&mut rng, 2048),
    };
    let mut key = made.map_err(|_| KeyError::Generate)?;
    key.set_comment(name);
    let text = key.to_openssh(LineEnding::LF).map_err(|_| KeyError::Generate)?;
    Ok(record(name, Zeroizing::new(text.to_string()), None, &key))
}

/// The key as a file OpenSSH reads, protected by its passphrase as before.
pub fn file_text(key: &Key) -> Result<Zeroizing<String>, KeyError> {
    if !key.private_key.starts_with("PuTTY") {
        return Ok(Zeroizing::new(key.private_key.lines().map(str::trim).collect::<Vec<_>>().join("\n")));
    }
    let passphrase = key.passphrase.as_ref().map(|value| value.as_str());
    let mut private = parse(&key.private_key, passphrase)?;
    if let Some(passphrase) = passphrase {
        private = private.encrypt(&mut russh::keys::key::safe_rng(), passphrase).map_err(|_| KeyError::Unreadable)?;
    }
    private.to_openssh(LineEnding::LF).map_err(|_| KeyError::Unreadable)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_generated_key_reads_back() {
        let key = generate("laptop", NewKind::Ed25519).unwrap();
        assert!(key.public_key.starts_with("ssh-ed25519 ") && key.public_key.ends_with(" laptop"));
        assert!(key.fingerprint.starts_with("SHA256:"));
        let again = import("again", &key.private_key.replace('\n', "\r\n"), Some("ignored")).unwrap();
        assert_eq!(again.fingerprint, key.fingerprint);
        assert!(again.passphrase.is_none());
        assert_eq!(import("x", &key.public_key, None).err(), Some(KeyError::Public));
        assert_eq!(import("x", "hello", None).err(), Some(KeyError::Unreadable));
    }

    /// OpenSSH reads each kind, and finds the size that was asked for.
    #[test]
    fn every_kind_that_can_be_made_is_what_it_says() {
        let dir = tempfile::tempdir().unwrap();
        for (kind, name, shown) in [
            (NewKind::Ed25519, "ssh-ed25519", "256 "),
            (NewKind::Ecdsa256, "ecdsa-sha2-nistp256", "256 "),
            (NewKind::Rsa4096, "ssh-rsa", "4096 "),
            (NewKind::Rsa2048, "ssh-rsa", "2048 "),
        ] {
            let key = generate("laptop", kind).unwrap();
            assert_eq!(key.kind, name);
            assert_eq!(import("again", &key.private_key, None).unwrap().fingerprint, key.fingerprint);
            let path = dir.path().join(name);
            crate::vault::write_atomic(&path, key.private_key.as_bytes()).unwrap();
            let Ok(told) = std::process::Command::new("ssh-keygen").arg("-lf").arg(&path).output() else { continue };
            let told = String::from_utf8_lossy(&told.stdout).into_owned();
            assert!(told.starts_with(shown) && told.contains(&key.fingerprint), "{told}");
        }
    }

    /// Every format people have on disk, made by OpenSSH itself.
    #[test]
    fn reads_what_ssh_keygen_writes() {
        let dir = tempfile::tempdir().unwrap();
        for (index, (args, encrypted)) in [
            (vec!["-t", "ed25519"], false),
            (vec!["-t", "ed25519"], true),
            (vec!["-t", "ecdsa", "-b", "256"], false),
            (vec!["-t", "rsa", "-b", "2048"], false),
            (vec!["-t", "rsa", "-b", "2048"], true),
            (vec!["-t", "rsa", "-b", "2048", "-m", "PEM"], false),
            (vec!["-t", "rsa", "-b", "2048", "-m", "PEM"], true),
            (vec!["-t", "rsa", "-b", "2048", "-m", "PKCS8"], false),
            (vec!["-t", "rsa", "-b", "2048", "-m", "PKCS8"], true),
        ]
        .into_iter()
        .enumerate()
        {
            let path = dir.path().join(format!("k{index}"));
            let made = std::process::Command::new("ssh-keygen")
                .args(&args)
                .args(["-q", "-C", "test", "-N", if encrypted { "open sesame" } else { "" }, "-f"])
                .arg(&path)
                .status();
            let Ok(status) = made else { return eprintln!("skipped: ssh-keygen is not available") };
            assert!(status.success());
            let text = std::fs::read_to_string(&path).unwrap();
            let public = std::fs::read_to_string(path.with_extension("pub")).unwrap();
            assert_eq!(is_encrypted(&text), encrypted, "{args:?}");
            if encrypted {
                assert_eq!(import("k", &text, None).err(), Some(KeyError::NeedsPassphrase), "{args:?}");
                assert_eq!(import("k", &text, Some("wrong")).err(), Some(KeyError::BadPassphrase), "{args:?}");
            }
            let key = import("k", &text, Some("open sesame")).unwrap_or_else(|error| panic!("{args:?}: {error}"));
            assert_eq!(key.public_key.split(' ').nth(1), public.split(' ').nth(1), "{args:?}");
            assert_eq!(file_text(&key).unwrap().trim(), text.trim(), "{args:?}");
        }
    }

    /// The files are throwaway keys made by puttygen.
    #[test]
    fn a_putty_key_becomes_one_openssh_reads() {
        for (text, passphrase) in [(include_str!("../tests/keys/plain.ppk"), None), (include_str!("../tests/keys/protected.ppk"), Some("open sesame"))] {
            let key = import("k", text, passphrase).unwrap();
            let file = file_text(&key).unwrap();
            assert!(file.contains("BEGIN OPENSSH PRIVATE KEY"));
            assert_eq!(is_encrypted(&file), passphrase.is_some());
            assert_eq!(import("k", &file, passphrase).unwrap().fingerprint, key.fingerprint);
        }
        assert_eq!(import("k", include_str!("../tests/keys/protected.ppk"), None).err(), Some(KeyError::NeedsPassphrase));
    }
}
