//! Hosts to import: what `~/.ssh/config` says, on Windows and in the WSL
//! distributions that are running. Nothing here is ever written.

use crate::vault::Host;
use std::path::{Path, PathBuf};

const INCLUDE_DEPTH: usize = 8;
const FORGES: [&str; 8] =
    ["github.com", "ssh.github.com", "gitlab.com", "altssh.gitlab.com", "bitbucket.org", "gitee.com", "codeberg.org", "ssh.dev.azure.com"];
const DEFAULT_KEYS: [&str; 3] = ["id_ed25519", "id_ecdsa", "id_rsa"];

/// A home directory with a `.ssh` in it, as this program reaches it.
#[derive(Clone, Debug)]
pub struct Home {
    /// Shown to the user: `Windows`, or the distribution.
    pub source: String,
    pub dir: PathBuf,
    /// What `/` is, when the paths in the file are not this system's.
    pub root: Option<PathBuf>,
    /// The WSL distribution it is in.
    pub distro: Option<String>,
    pub user: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub source: String,
    pub alias: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub identity: Option<PathBuf>,
    pub jump: Option<String>,
    /// Reached through a `ProxyCommand`, which this program does not run.
    pub proxy: bool,
    /// A git server: it takes the key, but gives no shell.
    pub site: bool,
}

struct Block {
    patterns: Vec<String>,
    options: Vec<(String, String)>,
}

impl Home {
    fn path(&self, text: &str) -> PathBuf {
        let text = text.replace("%d", "~");
        if let Some(rest) = text.strip_prefix("~/").or_else(|| text.strip_prefix("~\\")) {
            return self.dir.join(rest);
        }
        if let (Some(root), Some(rest)) = (&self.root, text.strip_prefix('/')) {
            return root.join(rest);
        }
        // An absolute path replaces the whole base.
        self.dir.join(".ssh").join(text)
    }

    /// A path in it the way its own system writes it.
    pub fn inside(&self, path: &Path) -> Option<String> {
        let rest = path.strip_prefix(self.root.as_ref()?).ok()?;
        Some(format!("/{}", rest.to_string_lossy().replace('\\', "/")))
    }
}

fn words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let (mut word, mut quoted, mut any) = (String::new(), false, false);
    for c in text.chars() {
        match c {
            '"' => (quoted, any) = (!quoted, true),
            c if c.is_whitespace() && !quoted => {
                if any {
                    words.push(std::mem::take(&mut word));
                }
                any = false;
            }
            c => {
                word.push(c);
                any = true;
            }
        }
    }
    if any {
        words.push(word);
    }
    words
}

fn wildcard(pattern: &str, name: &str) -> bool {
    let (pattern, name): (Vec<char>, Vec<char>) = (pattern.chars().collect(), name.chars().collect());
    let (mut p, mut n, mut star) = (0, 0, None);
    while n < name.len() {
        if p < pattern.len() && (pattern[p] == '?' || (pattern[p] == name[n] && pattern[p] != '*')) {
            (p, n) = (p + 1, n + 1);
        } else if p < pattern.len() && pattern[p] == '*' {
            star = Some((p, n));
            p += 1;
        } else if let Some((at, from)) = star {
            star = Some((at, from + 1));
            (p, n) = (at + 1, from + 1);
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

fn matches(patterns: &[String], name: &str) -> bool {
    let refused = patterns.iter().filter_map(|pattern| pattern.strip_prefix('!')).any(|pattern| wildcard(pattern, name));
    !refused && patterns.iter().any(|pattern| !pattern.starts_with('!') && wildcard(pattern, name))
}

fn included(pattern: &Path) -> Vec<PathBuf> {
    let name = pattern.file_name().unwrap_or_default().to_string_lossy().into_owned();
    if !name.contains(['*', '?']) {
        return vec![pattern.to_path_buf()];
    }
    let Ok(entries) = std::fs::read_dir(pattern.parent().unwrap_or(Path::new("."))) else { return Vec::new() };
    let mut files: Vec<PathBuf> =
        entries.flatten().filter(|entry| wildcard(&name, &entry.file_name().to_string_lossy())).map(|entry| entry.path()).collect();
    files.sort();
    files
}

fn read(home: &Home, file: &Path, depth: usize, blocks: &mut Vec<Block>) {
    let Ok(bytes) = std::fs::read(file) else { return };
    let text = String::from_utf8_lossy(&bytes);
    for line in text.trim_start_matches('\u{feff}').lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let end = line.find(|c: char| c.is_whitespace() || c == '=').unwrap_or(line.len());
        let option = line[..end].to_lowercase();
        let values = words(line[end..].trim_start().trim_start_matches('='));
        match option.as_str() {
            "host" => blocks.push(Block { patterns: values, options: Vec::new() }),
            // What a condition decides is only known while connecting.
            "match" => blocks.push(Block { patterns: Vec::new(), options: Vec::new() }),
            "include" if depth > 0 => {
                let patterns = blocks.last().map_or(vec!["*".to_string()], |block| block.patterns.clone());
                for file in values.iter().flat_map(|value| included(&home.path(value))) {
                    blocks.push(Block { patterns: patterns.clone(), options: Vec::new() });
                    read(home, &file, depth - 1, blocks);
                }
                blocks.push(Block { patterns, options: Vec::new() });
            }
            _ => {
                if blocks.is_empty() {
                    blocks.push(Block { patterns: vec!["*".into()], options: Vec::new() });
                }
                if let (Some(block), Some(value)) = (blocks.last_mut(), values.into_iter().next()) {
                    block.options.push((option, value));
                }
            }
        }
    }
}

/// The hosts one home directory's config names.
pub fn scan(home: &Home) -> Vec<Found> {
    let mut blocks = Vec::new();
    read(home, &home.dir.join(".ssh").join("config"), INCLUDE_DEPTH, &mut blocks);
    let mut aliases: Vec<&String> = Vec::new();
    for pattern in blocks.iter().flat_map(|block| &block.patterns) {
        if !pattern.contains(['*', '?', '!']) && !aliases.contains(&pattern) {
            aliases.push(pattern);
        }
    }
    aliases
        .into_iter()
        .map(|alias| {
            // The first value given wins, as in OpenSSH.
            let first = |names: &[&str]| {
                blocks.iter().filter(|block| matches(&block.patterns, alias)).flat_map(|block| &block.options).find(|(option, _)| names.contains(&option.as_str())).cloned()
            };
            let option = |name: &str| first(&[name]).map(|(_, value)| value);
            // Of these two only the one that comes first counts.
            let route = |name: &str| first(&["proxyjump", "proxycommand"]).filter(|(option, value)| option == name && !value.eq_ignore_ascii_case("none")).map(|(_, value)| value);
            let host = option("hostname").map_or(alias.clone(), |host| host.replace("%h", alias));
            let user = option("user").unwrap_or_else(|| home.user.clone());
            let site = FORGES.contains(&host.to_lowercase().as_str()) || user == "git";
            let identity = option("identityfile").map_or_else(
                || DEFAULT_KEYS.iter().map(|name| home.dir.join(".ssh").join(name)).find(|path| path.exists()),
                |path| Some(home.path(&path)),
            );
            Found {
                source: home.source.clone(),
                alias: alias.clone(),
                host,
                port: option("port").and_then(|port| port.parse().ok()).unwrap_or(22),
                user,
                identity,
                jump: route("proxyjump"),
                proxy: route("proxycommand").is_some(),
                site,
            }
        })
        .collect()
}

fn is_at(found: &Found, host: &Host) -> bool {
    found.host.eq_ignore_ascii_case(&host.host) && found.port == host.port && found.user == host.user
}

/// The saved host that `found` is reached through: the one of that name, or
/// the one it became when it was given another name here.
pub fn through<'a>(hosts: &'a [Host], found: &Found, all: &[Found]) -> Option<&'a Host> {
    let jump = found.jump.as_ref()?;
    hosts.iter().find(|host| host.alias == *jump).or_else(|| {
        let place = all.iter().find(|other| other.source == found.source && other.alias == *jump)?;
        hosts.iter().find(|host| is_at(place, host))
    })
}

/// Whether both are the same machine, whatever they are called. One address
/// behind two jump hosts is two machines.
pub fn is_same(hosts: &[Host], host: &Host, found: &Found, all: &[Found]) -> bool {
    let through = through(hosts, found, all).map(|jump| &jump.id);
    is_at(found, host) && host.jump_id.as_ref() == through && found.jump.is_some() == through.is_some()
}

/// This user's own home directory.
pub fn own_home() -> Option<Home> {
    let (dir, user) = if cfg!(windows) { ("USERPROFILE", "USERNAME") } else { ("HOME", "USER") };
    Some(Home {
        source: if cfg!(windows) { "Windows" } else { "本机" }.into(),
        dir: PathBuf::from(std::env::var_os(dir)?),
        root: None,
        distro: None,
        user: std::env::var(user).unwrap_or_default(),
    })
}

/// The home directories in the WSL distributions that are running; asking
/// never starts one.
#[cfg(windows)]
pub async fn wsl_homes() -> Vec<Home> {
    async fn output(args: &[&str]) -> Option<Vec<u8>> {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut command = tokio::process::Command::new("wsl.exe");
        command.args(args).stdin(std::process::Stdio::null()).creation_flags(CREATE_NO_WINDOW).kill_on_drop(true);
        let done = tokio::time::timeout(std::time::Duration::from_secs(5), command.output()).await.ok()?.ok()?;
        done.status.success().then_some(done.stdout)
    }
    let Some(listed) = output(&["--list", "--running", "--quiet"]).await else { return Vec::new() };
    // `wsl --list` prints UTF-16.
    let units: Vec<u16> = listed.chunks_exact(2).map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect();
    let mut homes = Vec::new();
    for name in String::from_utf16_lossy(&units).lines().map(|line| line.trim_matches(['\0', '\u{feff}', ' ', '\r'])) {
        if name.is_empty() || name.starts_with("docker-desktop") {
            continue;
        }
        let Some(answer) = output(&["--distribution", name, "--exec", "sh", "-c", "printf '%s\\n%s' \"$HOME\" \"$(id -un)\""]).await else { continue };
        let answer = String::from_utf8_lossy(&answer).into_owned();
        let Some((home, user)) = answer.split_once('\n') else { continue };
        let root = PathBuf::from(format!(r"\\wsl.localhost\{name}\"));
        homes.push(Home { source: format!("WSL {name}"), dir: root.join(home.trim_start_matches('/')), root: Some(root), distro: Some(name.into()), user: user.trim().into() });
    }
    homes
}

#[cfg(not(windows))]
pub async fn wsl_homes() -> Vec<Home> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_hosts_the_way_openssh_does() {
        let dir = tempfile::tempdir().unwrap();
        let ssh = dir.path().join(".ssh");
        std::fs::create_dir_all(ssh.join("conf.d")).unwrap();
        std::fs::write(ssh.join("id_rsa"), "x").unwrap();
        std::fs::write(
            ssh.join("config"),
            "Include conf.d/*.conf\n# c\nHost web web2\n  HostName=192.0.2.1\n  Port 2200\n  User deploy\n  IdentityFile \"~/keys/my key\"\n  ProxyJump bastion\n\
             Host bastion\n HostName 192.0.2.2\nHost github.com\n User git\nHost *.internal !x\n User nobody\nMatch host web\n Port 9\nHost *\n User root\n Port 22\n",
        )
        .unwrap();
        std::fs::write(ssh.join("conf.d/a.conf"), "Host db\n  HostName %h.example.com\n  IdentityFile /keys/db\n").unwrap();
        let home = Home { source: "t".into(), dir: dir.path().into(), root: Some("/mnt/root".into()), distro: None, user: "me".into() };
        let (sites, found): (Vec<_>, Vec<_>) = scan(&home).into_iter().partition(|found| found.site);
        assert_eq!(sites.iter().map(|site| site.alias.as_str()).collect::<Vec<_>>(), ["github.com"]);
        assert_eq!(home.inside(Path::new("/mnt/root/home/me/.ssh/k")).as_deref(), Some("/home/me/.ssh/k"));
        assert_eq!(found.iter().map(|host| host.alias.as_str()).collect::<Vec<_>>(), ["db", "web", "web2", "bastion"]);
        assert_eq!((found[0].host.as_str(), found[0].identity.as_deref()), ("db.example.com", Some(Path::new("/mnt/root/keys/db"))));
        let web = &found[1];
        assert_eq!((web.host.as_str(), web.port, web.user.as_str(), web.jump.as_deref()), ("192.0.2.1", 2200, "deploy", Some("bastion")));
        assert_eq!(web.identity, Some(dir.path().join("keys/my key")));
        assert_eq!((found[3].user.as_str(), found[3].port, found[3].identity.clone()), ("root", 22, Some(ssh.join("id_rsa"))));
    }

    #[test]
    fn only_the_first_proxy_option_counts() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(".ssh")).unwrap();
        std::fs::write(
            dir.path().join(".ssh/config"),
            "Host tunnel\n ProxyCommand cloudflared access ssh --hostname %h\nHost jump\n ProxyJump gate\nHost off\n ProxyCommand none\n\
             Host direct\n ProxyJump none\nHost *\n ProxyCommand nc %h %p\n ProxyJump other\n",
        )
        .unwrap();
        let home = Home { source: "t".into(), dir: dir.path().into(), root: None, distro: None, user: "me".into() };
        let found: Vec<_> = scan(&home).into_iter().map(|host| (host.alias, host.jump, host.proxy)).collect();
        let expected = [("tunnel", None, true), ("jump", Some("gate"), false), ("off", None, false), ("direct", None, false)];
        assert_eq!(found, expected.map(|(alias, jump, proxy)| (alias.to_string(), jump.map(str::to_string), proxy)));
    }

    #[test]
    fn patterns_match_like_a_shell() {
        for (pattern, name, expected) in [("*", "a", true), ("web-?", "web-1", true), ("web-?", "web-10", false), ("*.a.*", "x.a.b", true), ("a*b", "acc", false)] {
            assert_eq!(wildcard(pattern, name), expected, "{pattern} {name}");
        }
    }
}
