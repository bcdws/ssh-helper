//! Host key trust: the key pinned in the vault decides; a host that was never
//! connected to is checked against the local `known_hosts` first.

use base64::{Engine, engine::general_purpose::STANDARD as BASE64, engine::general_purpose::STANDARD_NO_PAD};
use hmac::{Hmac, Mac};
use russh::keys::{Algorithm, PublicKey};
use std::path::Path;

#[derive(Debug, PartialEq)]
pub enum Verdict {
    Match,
    /// Nothing is known about this host yet.
    Unknown,
    Mismatch {
        expected: Vec<String>,
    },
}

/// `ssh-ed25519 AAAA…`, without the comment.
pub fn encode(key: &PublicKey) -> String {
    let mut key = key.clone();
    key.set_comment("");
    key.to_openssh().unwrap_or_default().trim().to_string()
}

pub fn fingerprint_of(encoded: &str) -> Option<String> {
    PublicKey::from_openssh(encoded).ok().map(|key| crate::keys::fingerprint(&key))
}

fn name_matches(entry: &str, name: &str) -> bool {
    let Some(hashed) = entry.strip_prefix("|1|") else {
        return entry.split(',').any(|candidate| candidate == name);
    };
    let Some((salt, expected)) = hashed.split_once('|') else { return false };
    let (Ok(salt), expected) = (BASE64.decode(salt), expected.trim_end_matches('=')) else { return false };
    let mut mac = Hmac::<sha1::Sha1>::new_from_slice(&salt).expect("any key length");
    mac.update(name.as_bytes());
    STANDARD_NO_PAD.encode(mac.finalize().into_bytes()) == expected
}

/// Every key `known_hosts` lists for `host:port`, as `type base64`.
pub fn known_keys(text: &str, host: &str, port: u16) -> Vec<String> {
    // An entry without a port is about port 22: behind one address, another port
    // is often another machine.
    let name = if port == 22 { host.to_string() } else { format!("[{host}]:{port}") };
    text.lines()
        .map(str::trim)
        // `@cert-authority` and `@revoked` lines are not modeled.
        .filter(|line| !line.is_empty() && !line.starts_with(['#', '@']))
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let (entry, kind, key) = (fields.next()?, fields.next()?, fields.next()?);
            name_matches(entry, &name).then(|| format!("{kind} {key}"))
        })
        .collect()
}

/// The keys this host may present: the pinned one, else what `known_hosts` says.
pub fn trusted_keys(pin: Option<&str>, known_hosts: Option<&Path>, host: &str, port: u16) -> Vec<String> {
    match pin {
        Some(pin) => vec![pin.to_string()],
        None => known_hosts.and_then(|path| std::fs::read_to_string(path).ok()).map_or(Vec::new(), |text| known_keys(&text, host, port)),
    }
}

pub fn judge(offered: &str, trusted: &[String]) -> Verdict {
    if trusted.is_empty() {
        Verdict::Unknown
    } else if trusted.iter().any(|key| key == offered) {
        Verdict::Match
    } else {
        Verdict::Mismatch { expected: trusted.to_vec() }
    }
}

/// The algorithms to offer, those of a trusted key first: a server that also
/// has another key type must not look like a changed host.
pub fn preferred_algorithms(all: &[Algorithm], trusted: &[String]) -> Vec<Algorithm> {
    let known = |algorithm: &Algorithm| {
        let name = match algorithm {
            Algorithm::Rsa { .. } => "ssh-rsa",
            other => other.as_str(),
        };
        trusted.iter().any(|key| key.split(' ').next() == Some(name))
    };
    let (mut first, rest): (Vec<_>, Vec<_>) = all.iter().cloned().partition(known);
    first.extend(rest);
    first
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_plain_and_hashed_entries() {
        // `ssh-keygen -H` form of the name `192.0.2.7`.
        let salt = [7u8; 20];
        let mut mac = Hmac::<sha1::Sha1>::new_from_slice(&salt).unwrap();
        mac.update(b"192.0.2.7");
        let hashed = format!("|1|{}|{}", BASE64.encode(salt), BASE64.encode(mac.finalize().into_bytes()));
        let text = format!("# c\nweb,192.0.2.5 ssh-ed25519 AAA comment\n[192.0.2.6]:2222 ssh-rsa BBB\n{hashed} ssh-ed25519 CCC\n@revoked web ssh-rsa X\n");
        assert_eq!(known_keys(&text, "192.0.2.5", 22), ["ssh-ed25519 AAA"]);
        assert_eq!(known_keys(&text, "192.0.2.6", 2222), ["ssh-rsa BBB"]);
        assert!(known_keys(&text, "192.0.2.6", 22).is_empty());
        assert!(known_keys(&text, "192.0.2.5", 2222).is_empty(), "another port is another machine");
        assert_eq!(known_keys(&text, "192.0.2.7", 22), ["ssh-ed25519 CCC"]);
        assert_eq!(judge("a b", &[]), Verdict::Unknown);
        assert_eq!(judge("a b", &["a b".into()]), Verdict::Match);
        assert!(matches!(judge("a b", &["a c".into()]), Verdict::Mismatch { .. }));
    }

    #[test]
    fn asks_for_the_trusted_key_type_first() {
        let all = [Algorithm::Ed25519, Algorithm::Rsa { hash: None }];
        assert_eq!(preferred_algorithms(&all, &["ssh-rsa X".into()])[0], Algorithm::Rsa { hash: None });
        assert_eq!(preferred_algorithms(&all, &[])[0], Algorithm::Ed25519);
    }
}
