//! Puts a saved key into a `~/.ssh`, for the programs that look for it there:
//! git, with GitHub and the like.
//!
//! Only the window can ask for it, and only with the master password: from then
//! on the key is a file any program of this user can read. Nothing that is
//! there already is replaced, and the config file only grows.

use crate::sshconfig::{self, Home};
use crate::vault::{Site, stamp};
use std::io::{ErrorKind, Write};
use std::path::Path;

#[derive(Debug, PartialEq, thiserror::Error)]
pub enum InstallError {
    #[error("这里已经有不同的 {0}，不会覆盖它，请换一个文件名")]
    Exists(String),
    #[error("SSH 配置刚刚变了，请再确认一次")]
    Changed,
    #[error("无法读取 {0}")]
    Read(String),
    #[error("无法写入 {0}")]
    Write(String),
}

type Result<T> = std::result::Result<T, InstallError>;

pub struct Order<'a> {
    /// The name of the private key's file.
    pub file: &'a str,
    pub private: &'a str,
    pub public: &'a str,
    pub sites: &'a [Site],
}

/// What installing would do.
#[derive(Debug, PartialEq)]
pub struct Plan {
    /// The same key is there already.
    pub installed: bool,
    /// What the config file gets at its end; may be empty.
    pub config: String,
    /// Sites the config file already has with another key: it stays that way.
    pub kept: Vec<String>,
}

fn read(path: &Path) -> Result<Option<Vec<u8>>> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(_) => Err(InstallError::Read(shown(path))),
    }
}

fn shown(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

fn public_name(file: &str) -> String {
    format!("{file}.pub")
}

/// Whether the file is missing (true) or already right (false).
fn needed(path: &Path, text: &str) -> Result<bool> {
    let Some(bytes) = read(path)? else { return Ok(true) };
    let same = |a: &str, b: &str| a.lines().map(str::trim_end).eq(b.trim().lines().map(str::trim_end));
    if same(String::from_utf8_lossy(&bytes).trim(), text) { Ok(false) } else { Err(InstallError::Exists(shown(path))) }
}

/// Programs compare the key itself; a public key's comment may differ.
fn public_needed(path: &Path, text: &str) -> Result<bool> {
    let Some(bytes) = read(path)? else { return Ok(true) };
    let key = |text: &str| text.split_whitespace().take(2).map(str::to_string).collect::<Vec<_>>();
    if key(&String::from_utf8_lossy(&bytes)) == key(text) { Ok(false) } else { Err(InstallError::Exists(shown(path))) }
}

pub fn plan(home: &Home, order: &Order) -> Result<Plan> {
    let ssh = home.dir.join(".ssh");
    let key = ssh.join(order.file);
    let installed = !needed(&key, order.private)?;
    public_needed(&ssh.join(public_name(order.file)), order.public)?;
    let existing = read(&ssh.join("config"))?.unwrap_or_default();
    let known = sshconfig::scan(home);
    let (mut config, mut kept) = (String::new(), Vec::new());
    for site in order.sites {
        if let Some(found) = known.iter().find(|found| found.alias.eq_ignore_ascii_case(&site.alias)) {
            if found.identity.as_ref() != Some(&key) {
                kept.push(site.alias.clone());
            }
            continue;
        }
        config += &format!("\nHost {}\n", site.alias);
        if site.host != site.alias {
            config += &format!("    HostName {}\n", site.host);
        }
        if site.port != 22 {
            config += &format!("    Port {}\n", site.port);
        }
        config += &format!("    User git\n    IdentityFile ~/.ssh/{}\n    IdentitiesOnly yes\n", order.file);
    }
    if existing.is_empty() {
        config = config.trim_start().to_string();
    } else if !config.is_empty() && !existing.ends_with(b"\n") {
        config.insert(0, '\n');
    }
    Ok(Plan { installed, config, kept })
}

/// Do what `plan` said; `config` is the text the user agreed to.
pub fn install(home: &Home, order: &Order, config: &str) -> Result<()> {
    let agreed = plan(home, order)?;
    if agreed.config != config {
        return Err(InstallError::Changed);
    }
    let ssh = home.dir.join(".ssh");
    if !ssh.is_dir() {
        let failed = |_| InstallError::Write(".ssh".into());
        std::fs::create_dir(&ssh).map_err(failed)?;
        protect(home, &ssh, true).map_err(failed)?;
    }
    for (name, text, needed) in [
        (order.file.to_string(), order.private, !agreed.installed),
        (public_name(order.file), order.public, public_needed(&ssh.join(public_name(order.file)), order.public)?),
    ] {
        if needed {
            create(home, &ssh.join(&name), format!("{}\n", text.trim()).as_bytes()).map_err(|_| InstallError::Write(name))?;
        }
    }
    if agreed.config.is_empty() {
        return Ok(());
    }
    let path = ssh.join("config");
    let failed = |_| InstallError::Write("config".into());
    let Some(before) = read(&path)? else { return create(home, &path, config.as_bytes()).map_err(failed) };
    create(home, &ssh.join(format!("config.bak.{}", stamp())), &before).map_err(failed)?;
    // Added in place: the file may be a link into the user's dotfiles.
    let mut file = std::fs::OpenOptions::new().append(true).open(&path).map_err(failed)?;
    file.write_all(config.as_bytes()).and_then(|()| file.sync_all()).map_err(failed)
}

/// A new file only this user can read; it has no content before that is so.
fn create(home: &Home, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    let written = protect(home, path, false).and_then(|()| file.write_all(bytes)).and_then(|()| file.sync_all());
    drop(file);
    if written.is_err() {
        let _ = std::fs::remove_file(path);
    }
    written
}

/// ssh refuses a private key that others can read.
#[cfg(unix)]
fn protect(_home: &Home, path: &Path, dir: bool) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(if dir { 0o700 } else { 0o600 }))
}

#[cfg(windows)]
fn protect(home: &Home, path: &Path, dir: bool) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let system = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into())).join("System32");
    let mut command;
    if let Some(distro) = &home.distro {
        command = std::process::Command::new(system.join("wsl.exe"));
        let inside = home.inside(path).ok_or(ErrorKind::InvalidInput)?;
        command.args(["--distribution", distro, "--exec", "chmod", if dir { "700" } else { "600" }, &inside]);
    } else {
        let user = format!("{}\\{}", std::env::var("USERDOMAIN").unwrap_or_default(), std::env::var("USERNAME").unwrap_or_default());
        let rights = if dir { ":(OI)(CI)F" } else { ":F" };
        command = std::process::Command::new(system.join("icacls.exe"));
        // The user, SYSTEM and the administrators, as in the user's profile.
        command.arg(path).args(["/inheritance:r", "/grant:r", &format!("{user}{rights}"), &format!("*S-1-5-18{rights}"), &format!("*S-1-5-32-544{rights}")]);
    }
    let done = command.stdin(std::process::Stdio::null()).creation_flags(CREATE_NO_WINDOW).output()?;
    if done.status.success() { Ok(()) } else { Err(ErrorKind::PermissionDenied.into()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn site(alias: &str) -> Site {
        Site { alias: alias.into(), host: alias.into(), port: 22 }
    }

    fn check(home: &Home) {
        let ssh = home.dir.join(".ssh");
        let sites = [site("github.com"), Site { alias: "gitee.com".into(), host: "ssh.example.com".into(), port: 443 }];
        let order = Order { file: "id_git", private: "PRIVATE\nKEY\n", public: "ssh-ed25519 AAAA me", sites: &sites };
        let first = plan(home, &order).unwrap();
        assert_eq!(
            first.config,
            "Host github.com\n    User git\n    IdentityFile ~/.ssh/id_git\n    IdentitiesOnly yes\n\n\
             Host gitee.com\n    HostName ssh.example.com\n    Port 443\n    User git\n    IdentityFile ~/.ssh/id_git\n    IdentitiesOnly yes\n"
        );
        assert!(!first.installed && !ssh.exists(), "a plan changes nothing");
        assert_eq!(install(home, &order, "something else"), Err(InstallError::Changed));
        assert!(!ssh.exists());
        install(home, &order, &first.config).unwrap();
        assert_eq!(std::fs::read_to_string(ssh.join("id_git")).unwrap(), "PRIVATE\nKEY\n");
        assert_eq!(std::fs::read_to_string(ssh.join("id_git.pub")).unwrap(), "ssh-ed25519 AAAA me\n");

        // Again: nothing left to do.
        let again = plan(home, &order).unwrap();
        assert_eq!(again, Plan { installed: true, config: String::new(), kept: vec![] });
        install(home, &order, "").unwrap();
        assert_eq!(std::fs::read_dir(&ssh).unwrap().count(), 3);

        // Another key under the same name is refused; under its own, the site stays with the first.
        let other = Order { private: "OTHER", public: "ssh-ed25519 BBBB", ..order };
        assert_eq!(plan(home, &other), Err(InstallError::Exists("id_git".into())));
        let sites = [site("github.com"), site("gitlab.com")];
        let other = Order { file: "id_other", sites: &sites, ..other };
        let second = plan(home, &other).unwrap();
        assert_eq!(second.kept, ["github.com"]);
        assert!(second.config.starts_with("\nHost gitlab.com\n"));
        let before = std::fs::read_to_string(ssh.join("config")).unwrap();
        install(home, &other, &second.config).unwrap();
        assert_eq!(std::fs::read_to_string(ssh.join("config")).unwrap(), before.clone() + &second.config);
        let backup = std::fs::read_dir(&ssh).unwrap().flatten().find(|entry| entry.file_name().to_string_lossy().starts_with("config.bak.")).unwrap();
        assert_eq!(std::fs::read_to_string(backup.path()).unwrap(), before);
    }

    #[test]
    fn adds_a_key_and_replaces_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let home = Home { source: "t".into(), dir: dir.path().into(), root: None, distro: None, user: "me".into() };
        check(&home);
        #[cfg(unix)]
        for (name, mode) in [("", 0o700), ("id_git", 0o600), ("config", 0o600)] {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(dir.path().join(".ssh").join(name)).unwrap().permissions().mode() & 0o777, mode, "{name}");
        }
    }

    #[test]
    fn a_line_without_an_end_stays_whole() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(".ssh")).unwrap();
        std::fs::write(dir.path().join(".ssh/config"), "Host a\n  User b").unwrap();
        let home = Home { source: "t".into(), dir: dir.path().into(), root: None, distro: None, user: "me".into() };
        let sites = [site("github.com")];
        let plan = plan(&home, &Order { file: "k", private: "P", public: "a b", sites: &sites }).unwrap();
        assert!(plan.config.starts_with("\n\nHost github.com\n"));
    }

    /// From Windows into a distribution: `SSH_HELPER_WSL_HOME=<distro>:<empty directory in it>`.
    #[test]
    #[ignore = "needs Windows with WSL"]
    #[cfg(windows)]
    fn writes_into_wsl() {
        let given = std::env::var("SSH_HELPER_WSL_HOME").unwrap();
        let (distro, dir) = given.split_once(':').unwrap();
        let root = std::path::PathBuf::from(format!(r"\\wsl.localhost\{distro}\"));
        check(&Home { source: "t".into(), dir: root.join(dir.trim_start_matches('/')), root: Some(root), distro: Some(distro.into()), user: "me".into() });
    }
}
