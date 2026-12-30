//! One file over SFTP, on the host's shared connection.

use crate::errors::{Code, Failure, Result};
use crate::pool::Connection;
use russh_sftp::client::SftpSession;
use russh_sftp::client::error::Error as SftpError;
use russh_sftp::protocol::StatusCode;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Upload,
    Download,
}

pub struct Transfer {
    pub direction: Direction,
    pub local: PathBuf,
    pub remote: String,
    pub timeout: Duration,
    pub cancel: CancellationToken,
}

pub struct Transferred {
    pub bytes: u64,
    pub duration: Duration,
}

/// The local path must be absolute here. `/home/x` on Windows (or `C:\x`
/// elsewhere) would not fail by itself: it names a stray file somewhere else.
pub fn check_local_path(path: &str, private_dir: &Path) -> Result<PathBuf> {
    let local = PathBuf::from(path);
    if !local.is_absolute() {
        let hint = if cfg!(windows) && path.starts_with('/') {
            " (a file inside WSL is reachable as \\\\wsl.localhost\\<distro>\\…)"
        } else {
            ""
        };
        return Err(Failure::new(Code::LocalPath, format!("localPath \"{path}\" is not an absolute path on this machine{hint}")));
    }
    // This program's own files hold the vault: a download there would destroy it.
    let inside = |path: &Path| {
        let normal: PathBuf = path.components().collect();
        let (normal, private) = (normal.to_string_lossy().to_lowercase(), private_dir.to_string_lossy().to_lowercase());
        Path::new(&normal).starts_with(Path::new(&private))
    };
    let resolved = local.parent().and_then(|parent| parent.canonicalize().ok());
    let private = private_dir.canonicalize().unwrap_or_else(|_| private_dir.to_path_buf());
    if inside(&local) || local.components().any(|part| part.as_os_str() == "..") && resolved.is_none() || resolved.is_some_and(|dir| dir.starts_with(&private)) {
        return Err(Failure::new(Code::LocalPath, "localPath points into SSH Helper's own data directory"));
    }
    Ok(local)
}

/// SFTP does not know `~`: it would make a directory of that name. A relative
/// path starts at the login's home, which is what `~/` means.
pub fn from_home(remote: &str) -> String {
    match remote.strip_prefix("~/").map(|rest| rest.trim_start_matches('/')) {
        Some("") => ".".into(),
        Some(rest) => rest.into(),
        None => remote.into(),
    }
}

fn remote_failure(remote: &str, error: &SftpError) -> Failure {
    let code = match error {
        SftpError::Timeout | SftpError::IO(_) => Code::TransportLost,
        _ => Code::Error,
    };
    Failure::new(code, format!("remote file {remote}: {error}"))
}

fn local_failure(local: &Path, error: &std::io::Error) -> Failure {
    let code = if error.kind() == std::io::ErrorKind::StorageFull { Code::Error } else { Code::LocalPath };
    Failure::new(code, format!("local file {}: {error}", local.display()))
}

async fn create_remote_dirs(sftp: &SftpSession, remote: &str) -> Result<()> {
    let Some((parent, _)) = remote.rsplit_once('/') else { return Ok(()) };
    if parent.is_empty() || sftp.metadata(parent).await.is_ok() {
        return Ok(());
    }
    let mut current = String::new();
    for (index, segment) in parent.split('/').enumerate() {
        if index > 0 {
            current.push('/');
        }
        current.push_str(segment);
        if segment.is_empty() || sftp.metadata(current.as_str()).await.is_ok() {
            continue;
        }
        match sftp.create_dir(current.as_str()).await {
            Ok(()) => {}
            // Someone else may have just made it.
            Err(SftpError::Status(status)) if status.status_code == StatusCode::Failure => {}
            Err(error) => return Err(remote_failure(&current, &error)),
        }
    }
    Ok(())
}

/// Everything from one to the other, with each side's errors told apart.
async fn copy(
    source: &mut (impl AsyncReadExt + Unpin),
    target: &mut (impl AsyncWriteExt + Unpin),
    read_failed: impl Fn(std::io::Error) -> Failure,
    write_failed: impl Fn(std::io::Error) -> Failure,
) -> Result<u64> {
    let mut buffer = vec![0; 256 * 1024];
    let mut bytes = 0;
    loop {
        let read = source.read(&mut buffer).await.map_err(&read_failed)?;
        if read == 0 {
            return Ok(bytes);
        }
        target.write_all(&buffer[..read]).await.map_err(&write_failed)?;
        bytes += read as u64;
    }
}

async fn upload(sftp: &SftpSession, transfer: &Transfer) -> Result<u64> {
    let (local, remote) = (&transfer.local, transfer.remote.as_str());
    let mut source = tokio::fs::File::open(local).await.map_err(|error| local_failure(local, &error))?;
    if source.metadata().await.map_err(|error| local_failure(local, &error))?.is_dir() {
        return Err(Failure::new(Code::LocalPath, format!("localPath {} is a directory; one file per call", local.display())));
    }
    create_remote_dirs(sftp, remote).await?;
    let mut target = sftp.create(remote).await.map_err(|error| remote_failure(remote, &error))?;
    let bytes = copy(&mut source, &mut target, |error| local_failure(local, &error), |error| remote_failure(remote, &error.into())).await?;
    target.close().await.map_err(|error| remote_failure(remote, &error.into()))?;
    Ok(bytes)
}

async fn download(sftp: &SftpSession, transfer: &Transfer) -> Result<u64> {
    let (local, remote) = (&transfer.local, transfer.remote.as_str());
    let mut source = sftp.open(remote).await.map_err(|error| remote_failure(remote, &error))?;
    if source.metadata().await.is_ok_and(|metadata| metadata.is_dir()) {
        return Err(Failure::invalid(format!("remotePath {remote} is a directory; one file per call")));
    }
    if local.is_dir() {
        return Err(Failure::new(Code::LocalPath, format!("localPath {} is a directory; name the file", local.display())));
    }
    let dir = local.parent().unwrap_or(Path::new("."));
    tokio::fs::create_dir_all(dir).await.map_err(|error| local_failure(dir, &error))?;
    // Written beside the target and moved over it when complete, so a transfer
    // that stops halfway leaves the old file alone.
    let part = tempfile::Builder::new().prefix(".ssh-helper-").suffix(".part").tempfile_in(dir).map_err(|error| local_failure(local, &error))?;
    let mut target = tokio::fs::File::from_std(part.reopen().map_err(|error| local_failure(local, &error))?);
    let bytes = copy(&mut source, &mut target, |error| remote_failure(remote, &error.into()), |error| local_failure(local, &error)).await?;
    target.flush().await.map_err(|error| local_failure(local, &error))?;
    drop(target);
    // A temporary file is private; an ordinary download is not.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(local).map_or(0o644, |old| old.permissions().mode() & 0o777);
        let _ = std::fs::set_permissions(part.path(), std::fs::Permissions::from_mode(mode));
    }
    part.persist(local).map_err(|error| local_failure(local, &error.error))?;
    Ok(bytes)
}

pub async fn run(connection: &Arc<Connection>, transfer: Transfer) -> Result<Transferred> {
    let started = Instant::now();
    let work = async {
        let sftp = connection.sftp().await?;
        let moved = match transfer.direction {
            Direction::Upload => upload(&sftp, &transfer).await,
            Direction::Download => download(&sftp, &transfer).await,
        };
        let _ = sftp.close().await;
        moved
    };
    let bytes = tokio::select! {
        moved = work => moved?,
        () = transfer.cancel.cancelled() => return Err(Failure::cancelled()),
        () = tokio::time::sleep(transfer.timeout) => {
            return Err(Failure::new(Code::ExecTimeout, format!("transfer timed out after {} ms; it was cancelled", transfer.timeout.as_millis())));
        }
    };
    Ok(Transferred { bytes, duration: started.elapsed() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tilde_means_the_home() {
        for (given, sent) in [("~/a/b", "a/b"), ("~//etc/x", "etc/x"), ("~/", "."), ("/srv/~/x", "/srv/~/x"), ("~x", "~x"), ("a", "a")] {
            assert_eq!(from_home(given), sent);
        }
    }

    #[test]
    fn local_paths_must_be_absolute_and_not_ours() {
        let dir = tempfile::tempdir().unwrap();
        let own = dir.path().join("own");
        std::fs::create_dir(&own).unwrap();
        let foreign = if cfg!(windows) { "/home/x" } else { "C:\\x" };
        for path in ["x/y", "", foreign] {
            assert_eq!(check_local_path(path, &own).unwrap_err().code, Code::LocalPath);
        }
        assert!(check_local_path(dir.path().join("file").to_str().unwrap(), &own).is_ok());
        for path in [own.join("vault.json"), dir.path().join("other/../own/vault.json"), own.join("../own/vault.json")] {
            assert!(check_local_path(path.to_str().unwrap(), &own).is_err(), "{path:?}");
        }
    }
}
