//! The files on this computer that hold a saved key, for the user to delete
//! with it. A file is known by what is in it, never by its name alone.

use crate::keys;
use crate::sshconfig::{self, Home};
use crate::vault::Key;
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

const SIZE_MAX: u64 = 64 * 1024;

#[derive(Clone, Debug)]
pub struct KeyFile {
    pub path: PathBuf,
    /// Where it is, as its own system writes it.
    pub source: String,
    pub shown: String,
    /// Hosts of the SSH config that log in with it.
    pub users: Vec<String>,
}

/// A link is not followed: deleting it would leave the key where it is.
fn read(path: &Path) -> Option<Zeroizing<String>> {
    let about = std::fs::symlink_metadata(path).ok()?;
    (about.is_file() && about.len() <= SIZE_MAX).then(|| std::fs::read_to_string(path).ok().map(Zeroizing::new)).flatten()
}

fn holds(path: &Path, key: &Key) -> bool {
    read(path).is_some_and(|text| keys::is_private(&text, key) || (path.extension().is_some_and(|end| end == "pub") && keys::is_public(&text, key)))
}

/// One file can be written in several ways.
fn real(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.into())
}

/// The key's files in each `~/.ssh` and where its config points, each
/// followed by its `.pub`.
pub fn find(homes: &[Home], key: &Key) -> Vec<KeyFile> {
    let mut files: Vec<KeyFile> = Vec::new();
    let mut seen: Vec<PathBuf> = Vec::new();
    for home in homes {
        let named: Vec<(String, PathBuf)> = sshconfig::scan(home).into_iter().filter_map(|found| Some((found.alias, found.identity?))).collect();
        let mut paths: Vec<PathBuf> =
            std::fs::read_dir(home.dir.join(".ssh")).into_iter().flatten().flatten().map(|entry| entry.path()).collect();
        paths.sort();
        paths.extend(named.iter().map(|(_, path)| path.clone()));
        for path in paths {
            if !read(&path).is_some_and(|text| keys::is_private(&text, key)) {
                continue;
            }
            let place = real(&path);
            if seen.contains(&place) {
                continue;
            }
            let users = named.iter().filter(|(_, other)| real(other) == place).map(|(alias, _)| alias.clone()).collect();
            seen.push(place);
            let mut public = path.clone().into_os_string();
            public.push(".pub");
            let public = PathBuf::from(public);
            let file = |path: PathBuf, users| {
                let shown = home.inside(&path).unwrap_or_else(|| path.display().to_string());
                KeyFile { path, source: home.source.clone(), shown, users }
            };
            files.push(file(path, users));
            if holds(&public, key) {
                files.push(file(public, Vec::new()));
            }
        }
    }
    files
}

/// Delete a file that still holds the key. `false` when it is there after all.
pub fn delete(file: &KeyFile, key: &Key) -> bool {
    match std::fs::symlink_metadata(&file.path) {
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
        Ok(_) => holds(&file.path, key) && std::fs::remove_file(&file.path).is_ok(),
    }
}
