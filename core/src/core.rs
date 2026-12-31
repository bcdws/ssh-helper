//! What the MCP server and the window share: the vault, the pool, the queue
//! and the activity list.

use crate::activity::Activity;
use crate::approvals::Approvals;
use crate::pool::{Auth, HostKeys, Pool, Target, lock};
use crate::terminal::Terminals;
use crate::vault::{AuthKind, Contents, Host, Vault};
use russh::keys::PrivateKey;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::Notify;

/// Longest chain of jump hosts.
const MAX_JUMPS: usize = 4;

pub struct Core {
    /// This program's own files.
    pub dir: PathBuf,
    pub vault: Arc<Vault>,
    pub pool: Pool,
    pub approvals: Approvals,
    pub activity: Activity,
    pub terminals: Terminals,
    /// Something the window shows is different now.
    pub changed: Arc<Notify>,
    /// Opened keys by id: opening a protected one takes a while.
    keys: Mutex<HashMap<String, Arc<PrivateKey>>>,
    last_used: Mutex<Instant>,
}

struct Pins {
    vault: Arc<Vault>,
    changed: Arc<Notify>,
    known_hosts: Option<PathBuf>,
}

impl HostKeys for Pins {
    fn pin(&self, host_id: &str, key: &str) {
        let saved = self.vault.edit(|contents| {
            if let Some(host) = contents.hosts.iter_mut().find(|host| host.id == host_id && host.host_key.is_none()) {
                host.host_key = Some(key.to_string());
            }
        });
        if let Err(error) = saved {
            eprintln!("cannot save a host key: {}", error.code());
        }
        self.changed.notify_one();
    }

    fn known_hosts(&self) -> Option<PathBuf> {
        self.known_hosts.clone()
    }
}

impl Core {
    pub fn new(dir: PathBuf, known_hosts: Option<PathBuf>) -> Arc<Self> {
        let changed: Arc<Notify> = Default::default();
        let vault = Arc::new(Vault::load(dir.join("vault.json"), crate::chip::system()));
        Arc::new(Core {
            pool: Pool::new(Arc::new(Pins { vault: vault.clone(), changed: changed.clone(), known_hosts })),
            approvals: Approvals::new(changed.clone()),
            activity: Activity::new(changed.clone()),
            terminals: Terminals::default(),
            dir,
            vault,
            changed,
            keys: Default::default(),
            last_used: Mutex::new(Instant::now()),
        })
    }

    pub fn touch(&self) {
        *lock(&self.last_used) = Instant::now();
    }

    pub fn idle(&self) -> Duration {
        lock(&self.last_used).elapsed()
    }

    pub fn lock(&self) {
        self.vault.lock();
        self.drop_open();
    }

    /// End what still uses the contents from before.
    pub fn drop_open(&self) {
        self.approvals.deny_all();
        self.terminals.close_all();
        self.pool.close_all();
        lock(&self.keys).clear();
        self.changed.notify_one();
    }

    /// How to reach a host. What is wrong with its credentials is part of the
    /// answer, so it surfaces as a failed connection.
    pub fn target(&self, contents: &Contents, host: &Host) -> Target {
        self.target_through(contents, host, MAX_JUMPS)
    }

    fn target_through(&self, contents: &Contents, host: &Host, jumps: usize) -> Target {
        let unusable = |reason: &str| (Auth::Unusable(reason.to_string()), reason.to_string());
        let (mut auth, mut auth_id) = match host.auth {
            AuthKind::Agent => (Auth::Agent, "agent".to_string()),
            AuthKind::Password => match contents.passwords.get(&host.id) {
                Some(password) => (Auth::Password(password.clone()), format!("password:{:x}", Sha256::digest(password.as_bytes()))),
                None => unusable("no password is saved for this host"),
            },
            AuthKind::Key => match host.key_id.as_ref().and_then(|id| contents.keys.iter().find(|key| key.id == *id)) {
                None => unusable("no key is chosen for this host"),
                Some(key) => {
                    let mut opened = lock(&self.keys);
                    let known = opened.get(&key.id).cloned();
                    match known.map_or_else(|| crate::keys::parse(&key.private_key, key.passphrase.as_ref().map(|value| value.as_str())).map(Arc::new), Ok) {
                        Ok(private) => {
                            opened.insert(key.id.clone(), private.clone());
                            (Auth::Key(private), format!("key:{}", key.id))
                        }
                        Err(_) => unusable("the key chosen for this host cannot be opened"),
                    }
                }
            },
        };
        let mut jump = None;
        if let Some(id) = &host.jump_id {
            match contents.hosts.iter().find(|other| other.id == *id) {
                Some(other) if jumps > 0 => jump = Some(Box::new(self.target_through(contents, other, jumps - 1))),
                _ => (auth, auth_id) = unusable("the jump host of this host cannot be used"),
            }
        }
        Target {
            id: host.id.clone(),
            alias: host.alias.clone(),
            host: host.host.clone(),
            port: host.port,
            user: host.user.clone(),
            auth,
            pin: host.host_key.clone(),
            auth_id,
            jump,
        }
    }
}
