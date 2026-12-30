//! A throwaway sshd on 127.0.0.1, run as the current user with its own keys.
#![allow(dead_code)]

use ssh_core::pool::{Auth, HostKeys, Target};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub struct Sshd {
    pub dir: tempfile::TempDir,
    pub port: u16,
    child: Child,
}

fn keygen(path: &Path) {
    let status = Command::new("ssh-keygen").args(["-q", "-t", "ed25519", "-N", "", "-f"]).arg(path).status().unwrap();
    assert!(status.success());
}

/// Below the ports the system hands out by itself: with many tests at once, one
/// of those may be the near end of another connection a moment later.
pub fn free_port() -> u16 {
    loop {
        let port = 20000 + (uuid::Uuid::new_v4().as_u128() % 12000) as u16;
        if std::net::TcpListener::bind(("127.0.0.1", port)).is_ok() {
            return port;
        }
    }
}

impl Sshd {
    /// None when this machine has no sshd to test with.
    pub fn start() -> Option<Self> {
        let binary = ["/usr/sbin/sshd", "/usr/bin/sshd"].into_iter().find(|path| Path::new(path).exists())?;
        let dir = tempfile::tempdir().unwrap();
        keygen(&dir.path().join("host"));
        keygen(&dir.path().join("user"));
        std::fs::copy(dir.path().join("user.pub"), dir.path().join("authorized")).unwrap();
        std::fs::create_dir(dir.path().join("logs")).unwrap();
        let port = free_port();
        let mut sshd = Sshd { child: Command::new("true").spawn().unwrap(), dir, port };
        let _ = sshd.child.wait();
        let path = sshd.dir.path().display().to_string();
        std::fs::write(
            sshd.dir.path().join("config"),
            format!(
                "Port {port}\nListenAddress 127.0.0.1\nHostKey {path}/host\nAuthorizedKeysFile {path}/authorized\nPidFile none\nStrictModes no\nUsePAM no\nPasswordAuthentication no\nKbdInteractiveAuthentication no\nMaxStartups 100\nSetEnv SSH_HELPER_LOG_DIR={path}/logs\nSubsystem sftp internal-sftp\n"
            ),
        )
        .unwrap();
        sshd.run(binary);
        Some(sshd)
    }

    fn run(&mut self, binary: &str) {
        self.child = Command::new(binary)
            .args(["-D", "-e", "-f"])
            .arg(self.dir.path().join("config"))
            .stdout(Stdio::null())
            .stderr(std::fs::File::create(self.dir.path().join("sshd.log")).unwrap())
            .spawn()
            .unwrap();
        for _ in 0..100 {
            if std::net::TcpStream::connect(("127.0.0.1", self.port)).is_ok() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("sshd did not start: {}", std::fs::read_to_string(self.dir.path().join("sshd.log")).unwrap_or_default());
    }

    pub fn private_key(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("user")).unwrap()
    }

    pub fn user() -> String {
        String::from_utf8(Command::new("id").arg("-un").output().unwrap().stdout).unwrap().trim().to_string()
    }

    pub fn target(&self) -> Target {
        Target {
            id: "h1".into(),
            alias: "local".into(),
            host: "127.0.0.1".into(),
            port: self.port,
            user: Self::user(),
            auth: Auth::Key(Arc::new(ssh_core::keys::parse(&self.private_key(), None).unwrap())),
            pin: None,
            auth_id: "k1".into(),
            jump: None,
        }
    }

    fn children(pid: u32) -> Vec<u32> {
        let found = Command::new("pgrep").args(["-P", &pid.to_string()]).output().unwrap();
        String::from_utf8_lossy(&found.stdout).lines().filter_map(|line| line.parse().ok()).collect()
    }

    fn signal(name: &str, pids: &[u32]) {
        assert!(!pids.is_empty(), "no process to signal");
        assert!(Command::new("kill").arg(name).args(pids.iter().map(u32::to_string)).status().unwrap().success());
    }

    /// Kill everything that serves the open connections, not the listener.
    pub fn drop_connections(&self) {
        let mut pids = Self::children(self.child.id());
        for pid in pids.clone() {
            pids.extend(Self::children(pid));
        }
        Self::signal("-KILL", &pids);
    }

    /// Kill only the monitor: the connection stays open, and nothing answers.
    pub fn hang_connections(&self) {
        Self::signal("-KILL", &Self::children(self.child.id()));
    }
}

impl Drop for Sshd {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Default)]
pub struct Pins {
    pub pinned: Mutex<Vec<(String, String)>>,
    pub known_hosts: Option<PathBuf>,
}

impl HostKeys for Pins {
    fn pin(&self, host_id: &str, key: &str) {
        self.pinned.lock().unwrap().push((host_id.into(), key.into()));
    }

    fn known_hosts(&self) -> Option<PathBuf> {
        self.known_hosts.clone()
    }
}
