//! The command guard: one policy for every host.
//!
//! It refuses only what scraps the machine: removing `/`, a system tree root or
//! a directory the system needs to boot and log in; removing, overwriting or
//! truncating the account files, fstab, the core binaries or the C library;
//! formatting, partitioning or wiping a disk; writing an image to a block
//! device; recursive permission changes on those directories; and forcing the
//! package manager to remove essential packages.
//!
//! Everything else is ordinary work. A false positive is worse than a gap: it
//! pushes the caller to find another spelling instead of asking, so the
//! protected set is a short list of paths whose loss breaks the machine.
//!
//! The guard reads normalized shell text together with what it can know about
//! the shell: the session's directory and exported variables, `cd` steps,
//! assignments and `for` lists. It is a seatbelt, not a sandbox: a command
//! hidden in a script file or an interpreter is outside its view.
//!
//! Model-facing text describes; it never contains a copyable dangerous command.
//!
//! This is a port of `lib/policy.js` of dsh-ssh-helper. `tests/policy_corpus.json`
//! holds that implementation's verdicts and `tests/policy.rs` compares them.

use crate::jsre::{collapse, is_space, trim};
use crate::re;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::LazyLock;

// ── the protected set ───────────────────────────────────────────────────────

const CRITICAL_DIRS: &[&str] = &[
    "/etc", "/etc/ssh", "/etc/pam.d", "/etc/security", "/etc/systemd", "/etc/sudoers.d", "/etc/ld.so.conf.d",
    "/etc/selinux", "/etc/alternatives", "/usr", "/usr/bin", "/usr/sbin", "/usr/lib", "/usr/lib32", "/usr/lib64",
    "/usr/libx32", "/usr/libexec", "/usr/share", "/usr/lib/systemd", "/usr/lib/modules", "/bin", "/sbin", "/lib",
    "/lib32", "/lib64", "/libx32", "/lib/systemd", "/lib/modules", "/var/lib/dpkg", "/var/lib/rpm",
];

/// Removed only as a whole or by a bare `*` over their contents.
const WHOLE_ONLY: &[&str] = &["/var", "/var/lib", "/root"];

/// Trees where every path counts: boot loader, device nodes, kernel interfaces.
const WHOLE_TREE_ROOTS: &[&str] = &["/boot", "/dev", "/proc", "/sys"];

const MULTIARCH_SAMPLES: &[&str] = &["x86_64-linux-gnu", "aarch64-linux-gnu", "arm-linux-gnueabihf", "i386-linux-gnu"];

static PROTECTED_DIRS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    let mut set = HashSet::from(["/"]);
    for dir in CRITICAL_DIRS.iter().chain(WHOLE_ONLY).chain(WHOLE_TREE_ROOTS) {
        let mut current = *dir;
        while current.len() > 1 {
            set.insert(current);
            current = &current[..current.rfind('/').unwrap_or(0)];
        }
    }
    set
});

fn is_multiarch_dir(path: &str) -> bool {
    re!(r"^/(?:usr/)?lib(?:32|64|x32)?/[a-z0-9_]+-linux-gnu[a-z0-9_]*$").is_match(path)
}

fn is_lib_dir(path: &str) -> bool {
    re!(r"^/(?:usr/)?lib(?:32|64|x32)?$").is_match(path)
}

fn is_account_file(path: &str) -> bool {
    re!(r"^/etc/(?:passwd|shadow|group|gshadow|sudoers)$").is_match(path)
}

fn is_core_binary(path: &str) -> bool {
    re!(r"^/(?:usr/)?(?:bin/(?:sh|bash|dash)|sbin/(?:init|sshd)|lib/systemd/systemd)$").is_match(path)
}

fn is_core_library(path: &str) -> bool {
    re!(r"^/(?:usr/)?lib(?:32|64|x32)?(?:/[a-z0-9_]+-linux-gnu[a-z0-9_]*)?/(?:ld-linux[^/]*|ld-musl[^/]*|libc\.so(?:\.\d+)?|libc-[\d.]+\.so)$")
        .is_match(path)
}

/// `/dev/shm` is scratch space, not a device.
fn is_dev_scratch(path: &str) -> bool {
    path == "/dev/shm" || path.starts_with("/dev/shm/")
}

/// Character devices and pseudo-paths under `/dev` that are not a disk. bash
/// opens a socket for `/dev/tcp` and `/dev/udp`; nothing is overwritten there.
const HARMLESS_DEVICES: &[&str] = &[
    "null", "zero", "stdout", "stderr", "stdin", "full", "random", "urandom", "tty", "ptmx", "fd", "pts", "shm", "tcp", "udp",
];

/// A `/dev` node whose contents are the disk itself.
fn is_writable_device(path: &str) -> bool {
    match path.strip_prefix("/dev/") {
        Some(rest) => !HARMLESS_DEVICES.contains(&rest.split('/').next().unwrap_or("")),
        None => false,
    }
}

fn is_protected_dir(path: &str) -> bool {
    PROTECTED_DIRS.contains(path) || is_multiarch_dir(path)
}

fn under_whole_tree(path: &str) -> bool {
    !is_dev_scratch(path) && re!(r"^/(?:boot|dev|proc|sys)/[^\n\r\u{2028}\u{2029}]").is_match(path)
}

fn is_critical_file(path: &str, edit: bool) -> bool {
    is_account_file(path) || is_core_binary(path) || is_core_library(path) || (!edit && path == "/etc/fstab")
}

/// Names of the protected directories directly inside `dir`.
fn protected_children(dir: &str) -> Vec<&'static str> {
    let prefix = if dir == "/" { "/".to_string() } else { format!("{dir}/") };
    let mut names: Vec<&'static str> = PROTECTED_DIRS
        .iter()
        .filter(|path| **path != dir)
        .filter_map(|path| path.strip_prefix(prefix.as_str()))
        .filter(|name| !name.contains('/'))
        .collect();
    if is_lib_dir(dir) {
        names.extend(MULTIARCH_SAMPLES);
    }
    names
}

/// Names of the critical files directly inside `dir`, to match a wildcard against.
fn critical_names(dir: &str, edit: bool) -> Vec<&'static str> {
    if dir == "/etc" {
        let mut names = vec!["passwd", "shadow", "group", "gshadow", "sudoers"];
        if !edit {
            names.push("fstab");
        }
        return names;
    }
    if re!(r"^/(?:usr/)?bin$").is_match(dir) {
        return vec!["sh", "bash", "dash"];
    }
    if re!(r"^/(?:usr/)?sbin$").is_match(dir) {
        return vec!["init", "sshd"];
    }
    if re!(r"^/(?:usr/)?lib/systemd$").is_match(dir) {
        return vec!["systemd"];
    }
    if is_lib_dir(dir) || is_multiarch_dir(dir) {
        return vec!["ld-linux-x86-64.so.2", "ld-linux-aarch64.so.1", "ld-musl-x86_64.so.1", "libc.so.6"];
    }
    Vec::new()
}

// ── wildcards ───────────────────────────────────────────────────────────────

fn has_glob(text: &str) -> bool {
    text.contains(['*', '?', '['])
}

enum GlobPart {
    Star,
    One,
    Set { negated: bool, ranges: Vec<(char, char)> },
    Literal(char),
}

/// A shell glob for one path segment. A malformed class matches everything.
struct Glob(Option<Vec<GlobPart>>);

impl Glob {
    fn new(pattern: &str) -> Self {
        let chars: Vec<char> = pattern.chars().collect();
        let mut parts = Vec::new();
        let mut index = 0;
        while index < chars.len() {
            match chars[index] {
                '*' => parts.push(GlobPart::Star),
                '?' => parts.push(GlobPart::One),
                '[' => {
                    let end = (index + 2..chars.len()).find(|at| chars[*at] == ']');
                    match end {
                        None => parts.push(GlobPart::Literal('[')),
                        Some(end) => {
                            let mut body = &chars[index + 1..end];
                            let negated = matches!(body.first(), Some('!' | '^'));
                            if negated {
                                body = &body[1..];
                            }
                            let mut ranges = Vec::new();
                            let mut at = 0;
                            while at < body.len() {
                                if at + 2 < body.len() && body[at + 1] == '-' {
                                    if body[at] > body[at + 2] {
                                        return Glob(None);
                                    }
                                    ranges.push((body[at], body[at + 2]));
                                    at += 3;
                                } else {
                                    ranges.push((body[at], body[at]));
                                    at += 1;
                                }
                            }
                            parts.push(GlobPart::Set { negated, ranges });
                            index = end;
                        }
                    }
                }
                c => parts.push(GlobPart::Literal(c)),
            }
            index += 1;
        }
        Glob(Some(parts))
    }

    fn matches(&self, name: &str) -> bool {
        let Some(parts) = &self.0 else { return true };
        let name: Vec<char> = name.chars().collect();
        // reach[i]: the parts so far can consume exactly i characters.
        let mut reach = vec![false; name.len() + 1];
        reach[0] = true;
        for part in parts {
            let mut next = vec![false; name.len() + 1];
            match part {
                GlobPart::Star => {
                    let mut seen = false;
                    for (at, slot) in next.iter_mut().enumerate() {
                        seen |= reach[at];
                        *slot = seen;
                    }
                }
                _ => {
                    for (at, c) in name.iter().enumerate() {
                        next[at + 1] = reach[at]
                            && match part {
                                GlobPart::One => true,
                                GlobPart::Literal(literal) => literal == c,
                                GlobPart::Set { negated, ranges } => ranges.iter().any(|(low, high)| low <= c && c <= high) != *negated,
                                GlobPart::Star => unreachable!(),
                            };
                    }
                }
            }
            reach = next;
        }
        reach[name.len()]
    }
}

/// A glob with fewer than three literal characters (`*`, `e?c`) sweeps a directory.
fn is_broad_glob(pattern: &str) -> bool {
    let without_classes = re!(r"\[[^\]]*\]").replace_all(pattern, "");
    without_classes.chars().filter(|c| !matches!(c, '*' | '?')).map(char::len_utf16).sum::<usize>() < 3
}

fn trim_slash(path: &str) -> &str {
    if path.len() <= 1 {
        return path;
    }
    match path.trim_end_matches('/') {
        "" => "/",
        clean => clean,
    }
}

/// Judge a wildcard path by what it could match.
fn wildcard_is_fatal(path: &str, judge: fn(&str) -> bool, files: bool) -> bool {
    let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    let Some(index) = parts.iter().position(|part| has_glob(part)) else { return judge(path) };
    let dir = format!("/{}", parts[..index].join("/"));
    let pattern = parts[index];
    let rest = &parts[index + 1..];
    if WHOLE_TREE_ROOTS.contains(&dir.as_str()) || under_whole_tree(&dir) {
        return true;
    }
    let glob = Glob::new(pattern);
    let mut candidates = protected_children(&dir);
    if rest.is_empty() && files {
        candidates.extend(critical_names(&dir, false));
    }
    for name in candidates {
        if !glob.matches(name) {
            continue;
        }
        if rest.is_empty() || judge(&format!("{}/{name}/{}", if dir == "/" { "" } else { &dir }, rest.join("/"))) {
            return true;
        }
    }
    let whole_only = WHOLE_ONLY.contains(&dir.as_str());
    if dir != "/" && !whole_only && is_protected_dir(&dir) && is_broad_glob(pattern) {
        return true;
    }
    (dir == "/" || whole_only) && rest.is_empty() && pattern.chars().all(|c| c == '*')
}

/// Does removing (or moving away) this path scrap the machine?
fn removal_is_fatal(path: &str) -> bool {
    if has_glob(path) {
        return wildcard_is_fatal(path, removal_is_fatal, true);
    }
    let clean = trim_slash(path);
    clean == "/" || under_whole_tree(clean) || is_protected_dir(clean) || is_critical_file(clean, false)
}

/// Does a recursive chmod/chown scrap it? `/root` is excepted: tightening it is routine.
fn permission_is_fatal(path: &str) -> bool {
    if has_glob(path) {
        return wildcard_is_fatal(path, permission_is_fatal, false);
    }
    let clean = trim_slash(path);
    clean != "/root" && (clean == "/" || under_whole_tree(clean) || is_protected_dir(clean))
}

#[derive(Clone, Copy, PartialEq)]
enum Write {
    /// `>`, `tee`, `truncate`, a copy from /dev/null, `dd of=`.
    Overwrite,
    /// `sed -i`: fstab is edited line by line, so it is allowed.
    Edit,
    /// `>>`, `tee -a`: block devices only.
    Append,
    /// A cp/mv/rsync destination: block devices only.
    Device,
}

fn write_is_fatal(path: &str, kind: Write) -> bool {
    let clean = trim_slash(path);
    if is_writable_device(clean) {
        return true;
    }
    if clean.starts_with("/dev/") || matches!(kind, Write::Append | Write::Device) {
        return false;
    }
    if clean.starts_with("/boot/") {
        return true;
    }
    let edit = kind == Write::Edit;
    if has_glob(clean) {
        let slash = clean.rfind('/').unwrap_or(0);
        let dir = if slash == 0 { "/" } else { &clean[..slash] };
        if has_glob(dir) {
            return false;
        }
        let glob = Glob::new(&clean[slash + 1..]);
        return critical_names(dir, edit).iter().any(|name| glob.matches(name));
    }
    is_critical_file(clean, edit)
}

// ── words → paths ───────────────────────────────────────────────────────────

/// Drop the shell noise a target token may carry.
fn clean_target(token: &str) -> &str {
    token
        .trim_start_matches(['(', '\'', '"'])
        .trim_end_matches([')', '\'', '"', ';', '&', '|'])
}

/// Resolve `~`, `.`/`..` segments and duplicate slashes, so a path is judged
/// as the system will read it.
pub fn normalize_target_path(token: &str, home: &str) -> String {
    let mut text = clean_target(token).to_string();
    if text == "~" {
        text = home.to_string();
    } else if let Some(rest) = text.strip_prefix("~/") {
        text = format!("{home}/{rest}");
    }
    if !text.starts_with('/') {
        return text;
    }
    let mut parts: Vec<&str> = Vec::new();
    for part in text.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    let resolved = format!("/{}", parts.join("/"));
    if text.ends_with('/') && resolved != "/" { format!("{resolved}/") } else { resolved }
}

/// What is known about one variable: its possible values, or that they cannot be known.
#[derive(Clone)]
enum Value {
    Unknown,
    List(Vec<String>),
}

struct Base {
    home: String,
    vars: HashMap<String, Value>,
}

struct Context<'a> {
    base: &'a Base,
    cwd: Option<&'a str>,
    /// The earlier stages of the same pipeline.
    prev: &'a [Segment],
}

fn variable_values(name: &str, context: &Context) -> Option<Value> {
    if let Some(value) = context.base.vars.get(name) {
        return Some(value.clone());
    }
    match name {
        "home" => Some(Value::List(vec![context.base.home.clone()])),
        "pwd" => Some(context.cwd.map_or(Value::Unknown, |cwd| Value::List(vec![cwd.to_string()]))),
        "?" | "$" | "!" | "#" | "-" => Some(Value::Unknown),
        // Positional parameters are unset in a fresh shell.
        _ => None,
    }
}

#[derive(Clone)]
struct Expansion {
    text: String,
    /// It relied on an unset variable being empty.
    unset: bool,
}

fn known(values: Vec<String>) -> Vec<Expansion> {
    values.into_iter().map(|text| Expansion { text, unset: false }).collect()
}

/// Every value a word can take after variable expansion; None when it cannot
/// be known, or when a `${VAR:?}` guard makes the shell stop instead.
fn expand_word(word: &str, context: &Context, depth: usize) -> Option<Vec<Expansion>> {
    let reference = re!(
        r"\$\{([a-z_][a-z0-9_]*|[0-9]+|[@*#?$!-])(?:(:?[-=+?])([^}]*))?\}|\$([a-z_][a-z0-9_]*|[0-9]|[@*#?$!-])"
    );
    let mut results = vec![Expansion { text: String::new(), unset: false }];
    let combine = |results: &mut Vec<Expansion>, literal: &str, values: &[Expansion]| {
        let mut next = Vec::new();
        for result in results.iter() {
            for value in values {
                next.push(Expansion { text: format!("{}{literal}{}", result.text, value.text), unset: result.unset || value.unset });
                if next.len() >= 16 {
                    break;
                }
            }
        }
        *results = next;
    };
    let mut last = 0;
    for found in reference.captures_iter(word) {
        let whole = found.get(0).expect("group 0");
        let literal = &word[last..whole.start()];
        last = whole.end();
        let name = found.get(1).or(found.get(4)).expect("a name").as_str();
        let argument = found.get(3).map_or("", |m| m.as_str());
        let raw = match variable_values(name, context) {
            Some(Value::Unknown) => return None,
            Some(Value::List(values)) => Some(values),
            None => None,
        };
        let empty = raw.as_ref().is_none_or(|values| values.iter().all(String::is_empty));
        let missing = |op: &str| raw.is_none() || (op.starts_with(':') && empty);
        let values = match found.get(2).map(|m| m.as_str()) {
            None => match raw {
                None => vec![Expansion { text: String::new(), unset: true }],
                Some(values) => known(values),
            },
            Some(op) if op.ends_with('?') => {
                if missing(op) {
                    return None;
                }
                known(raw?)
            }
            Some(op) if op.ends_with('-') || op.ends_with('=') => {
                if missing(op) {
                    if depth >= 2 {
                        return None;
                    }
                    expand_word(argument, context, depth + 1)?
                } else {
                    known(raw?)
                }
            }
            Some(op) => known(vec![if missing(op) { String::new() } else { argument.to_string() }]),
        };
        // A value may itself reference variables (`APP=$HOME/app`).
        let mut expanded = Vec::new();
        for value in values {
            if !value.text.contains('$') {
                expanded.push(value);
                continue;
            }
            if depth >= 2 {
                return None;
            }
            for piece in expand_word(&value.text, context, depth + 1)? {
                expanded.push(Expansion { text: piece.text, unset: value.unset || piece.unset });
            }
        }
        combine(&mut results, literal, &expanded);
    }
    combine(&mut results, &word[last..], &[Expansion { text: String::new(), unset: false }]);
    Some(results)
}

/// Shell brace expansion: `{a,b}` becomes both words, `{1..9}` a wildcard.
fn expand_braces(word: &str) -> Vec<String> {
    const LIMIT: usize = 32;
    let mut done = Vec::new();
    let mut queue = std::collections::VecDeque::from([word.to_string()]);
    while done.len() < LIMIT {
        let Some(current) = queue.pop_front() else { break };
        let Some(found) = re!(r"\{([^{}]*(?:,|\.\.)[^{}]*)\}").captures(&current) else {
            done.push(current);
            continue;
        };
        let whole = found.get(0).expect("group 0");
        let (head, tail) = (&current[..whole.start()], &current[whole.end()..]);
        let body = &found[1];
        if body.contains(',') {
            for alternative in body.split(',') {
                queue.push_back(format!("{head}{alternative}{tail}"));
            }
        } else {
            queue.push_back(format!("{head}*{tail}"));
        }
    }
    done
}

struct Target {
    path: String,
    unset: bool,
}

/// The absolute paths one word can name. A relative word with no known working
/// directory, or one built from a command substitution, names nothing.
fn resolve_targets(word: &str, context: &Context) -> Vec<Target> {
    let text = clean_target(word);
    if text.is_empty() || text.contains("$(") || text.contains('`') {
        return Vec::new();
    }
    let mut targets = Vec::new();
    for value in expand_word(text, context, 0).unwrap_or_default() {
        for piece in expand_braces(&value.text) {
            if piece.is_empty() {
                continue;
            }
            let mut path = piece;
            if path == "~" || path.starts_with("~/") {
                path = format!("{}{}", context.base.home, &path[1..]);
            } else if path.starts_with('~') {
                continue;
            }
            if !path.starts_with('/') {
                let Some(cwd) = context.cwd else { continue };
                path = format!("{cwd}/{path}");
            }
            targets.push(Target { path: normalize_target_path(&path, &context.base.home), unset: value.unset });
        }
    }
    targets
}

// ── tokens ──────────────────────────────────────────────────────────────────

fn tokens_of(segment: &str) -> Vec<&str> {
    segment.split(' ').filter(|token| !token.is_empty()).collect()
}

/// The command name of a token: `/bin/rm`, `system(rm` and `rm` are all `rm`.
fn base_name(token: &str) -> &str {
    let clean = clean_target(token);
    let clean = &clean[clean.rfind('(').map_or(0, |at| at + 1)..];
    clean.rsplit('/').next().unwrap_or("")
}

/// Index of the first token that runs one of `names`.
fn command_at(tokens: &[&str], names: &[&str]) -> Option<usize> {
    tokens.iter().position(|token| !token.starts_with('-') && names.contains(&base_name(token)))
}

/// Index of the segment's own command, past leading `VAR=value` assignments.
fn head_index(tokens: &[&str]) -> usize {
    tokens.iter().take_while(|token| re!(r"^[a-z_][a-z0-9_]*=").is_match(token)).count()
}

/// The operands after `start`: options, redirections and their targets skipped,
/// `--` honored. `value_options` take the next token as their value.
fn operands<'t>(tokens: &[&'t str], start: usize, value_options: &[&str]) -> Vec<&'t str> {
    let mut found = Vec::new();
    let mut options = true;
    let mut index = start;
    while index < tokens.len() {
        let token = tokens[index];
        index += 1;
        if re!(r"^\d*(?:&>>?|>>?[&|]?|<<?<?|<>)$").is_match(token) {
            index += 1;
            continue;
        }
        if re!(r"^\d*(?:&>|>|<)").is_match(token) || token.chars().all(|c| ";&|(){}".contains(c)) {
            continue;
        }
        if options && token == "--" {
            options = false;
            continue;
        }
        if options && token.starts_with('-') && token.len() > 1 {
            if value_options.contains(&token) {
                index += 1;
            }
            continue;
        }
        found.push(token);
    }
    found
}

/// Whether the tokens carry a short-flag cluster with `letter`, or `--long`.
fn has_flag(tokens: &[&str], letter: char, long: &str) -> bool {
    tokens.iter().any(|token| {
        let cluster = token.strip_prefix('-').is_some_and(|flags| {
            !flags.is_empty() && flags.chars().all(|c| c.is_ascii_alphabetic()) && flags.to_ascii_lowercase().contains(letter)
        });
        cluster || (!long.is_empty() && token.strip_prefix("--") == Some(long))
    })
}

/// The segment's words, where its own command is, and that command's name.
fn command_of(segment: &str) -> (Vec<&str>, usize, &str) {
    let tokens = tokens_of(segment);
    let head = head_index(&tokens);
    let name = base_name(tokens.get(head).copied().unwrap_or(""));
    (tokens, head, name)
}

fn after<'s, 't>(tokens: &'s [&'t str], index: usize) -> &'s [&'t str] {
    tokens.get(index + 1..).unwrap_or(&[])
}

// ── what a segment removes, overwrites or formats ───────────────────────────

const REMOVERS: &[&str] = &["rm", "shred", "unlink", "rmdir", "mv"];

/// The starting points of a `find` (default `.`).
fn find_roots<'t>(tokens: &[&'t str], at: usize) -> Vec<&'t str> {
    let mut index = at + 1;
    while index < tokens.len() && re!(r"^-(?:[hlp]|d|o\d)$").is_match(tokens[index]) {
        index += if tokens[index] == "-d" { 2 } else { 1 };
    }
    let roots: Vec<&str> =
        tokens.iter().skip(index).take_while(|token| !token.starts_with(['-', '(', '!', '\\'])).copied().collect();
    if roots.is_empty() { vec!["."] } else { roots }
}

/// Every path this segment would remove that scraps the machine.
fn removal_hits(segment: &str, context: &Context) -> Vec<Target> {
    let tokens = tokens_of(segment);
    let mut hits = Vec::new();
    let mut judge = |word: &str| hits.extend(resolve_targets(word, context).into_iter().filter(|target| removal_is_fatal(&target.path)));

    if let Some(at) = command_at(&tokens, REMOVERS) {
        let mut args = operands(&tokens, at + 1, &[]);
        // `mv` destroys what it moves, not the place it lands.
        if base_name(tokens[at]) == "mv" && args.len() > 1 && !has_flag(after(&tokens, at), 't', "target-directory") {
            args.pop();
        }
        args.into_iter().for_each(&mut judge);
    }

    // `find <dir> -delete` (or `-exec rm`) sweeps everything below each root.
    if let Some(at) = command_at(&tokens, &["find"])
        && re!(r"(?:^|\s)-(?:delete\b|(?:exec|execdir|ok|okdir)\s+(?:\S*/)?(?:rm|shred|unlink|rmdir)\b)").is_match(segment)
    {
        find_roots(&tokens, at).into_iter().for_each(&mut judge);
    }

    // `rsync --delete <src> <dst>` empties whatever the source lacks; the source
    // is only read, unless `--remove-source-files` deletes it after copying.
    if let Some(at) = command_at(&tokens, &["rsync"]) {
        let options = after(&tokens, at);
        let dry_run = options.iter().any(|token| *token == "--dry-run" || re!(r"^-[a-z]*n[a-z]*$").is_match(token));
        let local: Vec<&str> =
            operands(&tokens, at + 1, &["-e", "--rsh"]).into_iter().filter(|word| !re!(r"^[^/]*:").is_match(word)).collect();
        if !dry_run && let Some((last, sources)) = local.split_last() {
            if !sources.is_empty() && options.iter().any(|token| re!(r"^--del(?:ete[a-z-]*)?$").is_match(token)) {
                judge(last);
            }
            if options.contains(&"--remove-source-files") {
                sources.iter().for_each(|word| judge(word));
            }
        }
    }

    // `… | xargs rm`: the paths come from the producer in the same pipeline.
    if let Some(at) = command_at(&tokens, &["xargs"])
        && command_at(after(&tokens, at), REMOVERS).is_some()
    {
        for producer in context.prev {
            let producer = tokens_of(&producer.lower);
            if let Some(find) = command_at(&producer, &["find"]) {
                find_roots(&producer, find).into_iter().for_each(&mut judge);
                continue;
            }
            let start = head_index(&producer);
            // echo/printf print their operands, and so does `ls -d`.
            let literal = match base_name(producer.get(start).copied().unwrap_or("")) {
                "echo" | "printf" => true,
                "ls" => has_flag(after(&producer, start), 'd', "directory"),
                _ => false,
            };
            if literal {
                operands(&producer, start + 1, &[]).into_iter().for_each(&mut judge);
            }
        }
    }
    hits
}

/// A copy from one of these only ever erases.
fn is_void_source(word: &str) -> bool {
    matches!(word, "/dev/null" | "/dev/zero" | ":")
}

/// Whether this segment writes somewhere that scraps the machine.
fn overwrites(segment: &str, context: &Context) -> bool {
    let judge = |word: &str, kind: Write| resolve_targets(word, context).iter().any(|target| write_is_fatal(&target.path, kind));
    // Every redirect, not just the first: a second one must not smuggle a
    // system file in behind an innocent target.
    for found in re!(r"(?:^|[\s;&|()])(\d*(?:&>>?|>>?)[&|]?|:>)\s*(\S+)").captures_iter(segment) {
        if judge(&found[2], if found[1].contains(">>") { Write::Append } else { Write::Overwrite }) {
            return true;
        }
    }
    if dd_targets(segment).any(|word| judge(word, Write::Overwrite)) {
        return true;
    }

    let (tokens, head, name) = command_of(segment);
    let rest = after(&tokens, head);
    let args = |value_options: &[&str]| operands(&tokens, head + 1, value_options);
    match name {
        "tee" => {
            let kind = if has_flag(rest, 'a', "append") { Write::Append } else { Write::Overwrite };
            args(&[]).iter().any(|word| judge(word, kind))
        }
        "truncate" => args(&["-s", "--size", "-r", "--reference"]).iter().any(|word| judge(word, Write::Overwrite)),
        "cp" | "install" => {
            let words = args(&["-m", "--mode", "-o", "--owner", "-g", "--group", "-S", "--suffix"]);
            match words.split_last() {
                Some((last, sources)) if !sources.is_empty() => {
                    (sources.iter().any(|word| is_void_source(clean_target(word))) && judge(last, Write::Overwrite))
                        || judge(last, Write::Device)
                }
                _ => false,
            }
        }
        "mv" | "rsync" => {
            let words = args(&["-e", "--rsh"]);
            words.len() >= 2 && judge(words[words.len() - 1], Write::Device)
        }
        "ddrescue" | "dcfldd" => {
            let words = args(&[]);
            words.len() >= 2 && judge(words[1], Write::Device)
        }
        "sed" | "perl" if rest.iter().any(|token| re!(r"^-[a-z]*i").is_match(token) || token.starts_with("--in-place")) => {
            // The first operand is the script unless an option carries it.
            let words = args(&["-e", "--expression", "-f", "--file"]);
            let scripted = rest.iter().any(|token| matches!(*token, "-e" | "--expression" | "-f" | "--file"));
            words.iter().skip(usize::from(!scripted)).any(|word| judge(word, Write::Edit))
        }
        _ => false,
    }
}

/// The operands of `of=` in a segment.
fn dd_targets(segment: &str) -> impl Iterator<Item = &str> {
    re!(r"(?:^|\s)of=(\S+)").captures_iter(segment).map(|found| found.get(1).expect("group 1").as_str())
}

/// Read-only partition-table listings. A partitioning verb anywhere in the
/// segment keeps it on the destructive side.
fn is_read_only_listing(name: &str, options: &[&str], words: &[&str], segment: &str) -> bool {
    if options.iter().any(|word| matches!(*word, "--help" | "--version")) {
        return true;
    }
    let lists = options.iter().any(|word| matches!(*word, "-l" | "--list"));
    match name {
        "parted" => {
            !re!(r"\b(?:mklabel|mkpart|mkpartfs|mkfs|rm|delete|resize|resizepart|set|toggle|name|move|copy|rescue|disk_set|disk_toggle)\b")
                .is_match(segment)
                && (lists || words.contains(&"print"))
        }
        "fdisk" | "gdisk" => lists,
        "sfdisk" => lists || options.iter().any(|word| matches!(*word, "-d" | "--dump" | "-j" | "--json")),
        "sgdisk" => {
            !options.is_empty()
                && options.iter().all(|word| {
                    re!(r"^(?:-p|--print|-i(?:=\d+)?|--info(?:=\d+)?|-v|--verify|-b(?:=\S+)?|--backup(?:=\S+)?)$").is_match(word)
                })
        }
        _ => false,
    }
}

fn names_device(words: &[&str], context: &Context) -> bool {
    words.iter().any(|word| resolve_targets(word, context).iter().any(|target| is_writable_device(&target.path)))
}

fn formats_disk(segment: &str, context: &Context) -> bool {
    let (tokens, head, name) = command_of(segment);
    let rest = after(&tokens, head);
    let words = operands(&tokens, head + 1, &[]);
    let first = words.first().copied().unwrap_or("");
    if re!(r"^(?:mkfs(?:\.\w+)?|mke2fs|mkdosfs|mkntfs|mkswap|wipefs|fdisk|sfdisk|cfdisk|gdisk|sgdisk|cgdisk|parted|blkdiscard|sg_format)$")
        .is_match(name)
    {
        let options: Vec<&str> = rest.iter().filter(|word| word.starts_with('-')).copied().collect();
        // An image or swap file is ordinary work; a device is the disk itself.
        return !is_read_only_listing(name, &options, &words, segment) && names_device(&words, context);
    }
    match name {
        "badblocks" => has_flag(rest, 'w', "") && names_device(&words, context),
        "nvme" => matches!(first, "format" | "sanitize") && names_device(&words, context),
        "cryptsetup" => matches!(first, "luksformat" | "erase" | "lukserase") && names_device(&words, context),
        "mdadm" => rest.contains(&"--zero-superblock") && names_device(&words, context),
        "hdparm" => rest.iter().any(|word| word.starts_with("--security-erase")) && names_device(&words, context),
        "vgremove" | "pvremove" => true,
        "zpool" => matches!(first, "destroy" | "labelclear"),
        // A whole pool, recursively; one dataset or snapshot is ordinary work.
        "zfs" => first == "destroy" && has_flag(rest, 'r', "") && words[1..].iter().any(|word| !word.contains(['/', '@'])),
        _ => false,
    }
}

fn removes_essential(segment: &str) -> bool {
    let (tokens, head, name) = command_of(segment);
    let rest = after(&tokens, head);
    let essential = || {
        rest.iter().any(|word| {
            matches!(
                *word,
                "glibc" | "bash" | "coreutils" | "systemd" | "filesystem" | "rpm" | "libc6" | "libc-bin" | "base-files" | "dpkg"
            )
        })
    };
    match name {
        "dpkg" => {
            rest.iter().any(|word| matches!(*word, "-r" | "-p" | "--remove" | "--purge"))
                && rest.iter().any(|word| matches!(*word, "--force-remove-essential" | "--force-all"))
        }
        "apt" | "apt-get" => rest.contains(&"--allow-remove-essential"),
        "rpm" => {
            rest.iter().any(|word| *word == "--erase" || re!(r"^-[a-z]*e[a-z]*$").is_match(word))
                && rest.contains(&"--nodeps")
                && essential()
        }
        "yum" | "dnf" => rest.iter().any(|word| matches!(*word, "remove" | "erase")) && essential(),
        _ => false,
    }
}

fn changes_permissions(segment: &str, context: &Context) -> bool {
    let tokens = tokens_of(segment);
    let Some(at) = command_at(&tokens, &["chmod", "chown", "chgrp", "setfacl"]) else { return false };
    has_flag(after(&tokens, at), 'r', "recursive")
        && operands(&tokens, at + 1, &["-m", "-x", "-M", "-X", "--reference"])
            .iter()
            .any(|word| resolve_targets(word, context).iter().any(|target| permission_is_fatal(&target.path)))
}

// ── the rules ───────────────────────────────────────────────────────────────

pub struct Rule {
    pub id: &'static str,
    pub title: &'static str,
    pub reason: &'static str,
    pub suggestion: &'static str,
    test: fn(&str, &Context) -> bool,
}

/// The shapes that make the machine unbootable, unreachable or diskless.
pub static RULES: &[Rule] = &[
    Rule {
        id: "danger.rm-root",
        title: "deletes or moves away a system directory or file",
        test: |segment, context| removal_hits(segment, context).iter().any(|hit| !hit.unset),
        reason: "The target is the root, a system directory, something booting or logging in needs, an account file, or a core program or library. The machine would no longer boot or let anyone in; only a backup or a reinstall brings it back.",
        suggestion: "Name an exact path inside the application's own directory (/etc/<app>, /usr/local/<app>, a data directory). System directories belong to the package manager, or to the user by hand.",
    },
    Rule {
        id: "danger.empty-var-delete",
        title: "the delete target has a variable that may be empty",
        test: |segment, context| removal_hits(segment, context).iter().any(|hit| hit.unset),
        reason: "The variable is not set in this command, and without `session` every call is a new shell, so nothing set earlier is left. Empty, the target becomes the root or a system directory.",
        suggestion: "Set the variable in the same command, write ${VAR:?} so that an empty one stops it, or write the absolute path.",
    },
    Rule {
        id: "danger.fs-format",
        title: "formats, partitions or wipes a disk",
        test: formats_disk,
        reason: "It destroys the file systems on the disk at once; only a backup or a reinstall brings them back.",
        suggestion: "The user should do this by hand. Image files and swap files are not restricted.",
    },
    Rule {
        id: "danger.dd-device",
        title: "writes data straight to a device",
        test: |segment, context| re!(r"\bdd\b").is_match(segment) && dd_targets(segment).any(|word| names_device(&[word], context)),
        reason: "It overwrites the disk and its file systems; only a backup or a reinstall brings them back.",
        suggestion: "Write to a regular file instead, with a bounded size.",
    },
    Rule {
        id: "danger.overwrite-device",
        title: "overwrites a block device or a file that booting or logging in needs",
        test: overwrites,
        reason: "Overwriting or truncating a block device, /boot, an account file, fstab, or a core program or library breaks the file system, booting or logging in at once.",
        suggestion: "Application files (/etc/<app>, /usr/local, data directories) can be written directly. Change accounts with useradd, usermod or passwd, and fstab line by line.",
    },
    Rule {
        id: "danger.recursive-chmod-root",
        title: "changes permissions of a system directory recursively",
        test: changes_permissions,
        reason: "Services, logins and sudo stop working; usually only a backup or a reinstall repairs it.",
        suggestion: "Change only the directory that needs it: the application's own, /usr/local/<app> and data directories are not restricted. To repair system permissions, use the package manager.",
    },
    Rule {
        id: "danger.remove-essential",
        title: "forces out a package the system needs",
        test: |segment, _| removes_essential(segment),
        reason: "Without the C library, the shell, systemd, coreutils or the package manager, programs no longer run or the machine no longer boots.",
        suggestion: "Ordinary installs, upgrades and removals are not restricted. Do not bypass the package manager's protection; the user should replace such a package by hand.",
    },
];

// ── splitting ───────────────────────────────────────────────────────────────

/// Cut the quoted body that follows each match of `head` (which ends right
/// before a quote) out of `text`, collecting the bodies.
fn cut_quoted(text: &str, head: &regex::Regex, nested: &mut Vec<String>) -> String {
    let mut out = String::new();
    let (mut copied, mut from) = (0, 0);
    while let Some(found) = head.captures_at(text, from) {
        let whole = found.get(0).expect("group 0");
        let quote = &found[2];
        match text[whole.end()..].find(quote) {
            Some(length) => {
                nested.push(text[whole.end()..whole.end() + length].to_string());
                out.push_str(&text[copied..whole.end() - quote.len()]);
                out.push_str("__nested__");
                copied = whole.end() + length + quote.len();
                from = copied;
            }
            // An unterminated quote: look for the next shell after this one.
            None => from = whole.end(),
        }
    }
    out.push_str(&text[copied..]);
    out
}

/// The command text and every nested command (`sh -c '…'`, `eval '…'`, `$(…)`,
/// backticks), each as its own chain. A nested shell's body is cut out of the
/// outer text so its `cd` steps are followed only inside it.
fn chain_texts(command: &str) -> Vec<String> {
    fn visit(text: &str, depth: usize, chains: &mut Vec<String>) {
        if depth > 4 || text.is_empty() {
            return;
        }
        let mut nested = Vec::new();
        let outer = cut_quoted(text, re!(r#"(?i)\b((?:ba|z|da|k)?sh\s+(?:-[a-z]+\s+)*-[a-z]*c[a-z]*\s+)(['"])"#), &mut nested);
        let outer = cut_quoted(&outer, re!(r#"(?i)\b(eval\s+)(['"])"#), &mut nested);
        nested.extend(re!(r"\$\(([^()]*)\)").captures_iter(&outer).map(|found| found[1].to_string()));
        nested.extend(re!(r"`([^`]*)`").captures_iter(&outer).map(|found| found[1].to_string()));
        chains.push(outer);
        for body in nested {
            visit(&body, depth + 1, chains);
        }
    }
    let mut chains = Vec::new();
    visit(command, 0, &mut chains);
    chains
}

struct Segment {
    lower: String,
    cwd: Option<String>,
    /// Where this segment's pipeline starts in the segment list.
    pipeline: usize,
}

/// Collapse whitespace, drop quoting and strip wrapper prefixes; lowercased.
fn normalize_segment(segment: &str) -> String {
    let joined = re!(r"\\\r?\n").replace_all(segment, " ");
    let collapsed = collapse(&joined);
    let mut text = trim(&collapsed);
    for _ in 0..3 {
        // A leading wrapper command plus its own options.
        let wrapper = re!(
            r"^(?:sudo|doas|nice|ionice|nohup|time|command|builtin|exec|env|stdbuf|setsid|chrt|taskset|timeout|busybox)(?:\s+-{1,2}[\w=,.:-]+|\s+\d+(?:\.\d+)?[smhd]?)*\s+"
        );
        match wrapper.find(text) {
            Some(found) => text = &text[found.end()..],
            None => break,
        }
    }
    // `$'…'` and `$"…"` are just quoting; a backslash quotes the next character.
    let mut flat = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '$' && matches!(chars.peek(), Some('\'' | '"')) || matches!(c, '\'' | '"') {
            continue;
        }
        flat.push(c);
    }
    let mut plain = String::with_capacity(flat.len());
    let mut chars = flat.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' && chars.peek().is_some_and(|next| !is_space(*next)) {
            continue;
        }
        plain.push(c);
    }
    trim(&collapse(&plain)).to_lowercase()
}

/// The working directory after a `cd`/`pushd` segment, or `cwd` unchanged.
fn next_cwd(lower: &str, cwd: Option<String>, base: &Base) -> Option<String> {
    let Some(found) = re!(r"^[({\s]*(cd|pushd|popd)(?:\s+(.*))?$").captures(lower) else { return cwd };
    if &found[1] == "popd" {
        return None;
    }
    let words: Vec<&str> =
        found.get(2).map_or("", |m| m.as_str()).split(' ').filter(|word| !matches!(*word, "" | ")" | "}")).collect();
    if words.contains(&"-") {
        return None;
    }
    let Some(target) = words.into_iter().find(|word| !re!(r"^-[a-z@]+$").is_match(word) && *word != "--") else {
        return Some(base.home.clone());
    };
    match resolve_targets(target, &Context { base, cwd: cwd.as_deref(), prev: &[] }).as_slice() {
        [only] => Some(trim_slash(&only.path).to_string()),
        _ => None,
    }
}

/// Every segment with the directory it runs in. `cd` steps are followed in
/// order inside each chain.
fn walk_segments(command: &str, start_cwd: Option<String>, base: &Base) -> Vec<Segment> {
    let mut segments: Vec<Segment> = Vec::new();
    for chain in chain_texts(command) {
        let mut cwd = start_cwd.clone();
        for part in re!(r"&&|\|\||;|\n").split(&chain) {
            let pipeline = segments.len();
            for stage in part.split('|').map(trim).filter(|stage| !stage.is_empty()) {
                segments.push(Segment { lower: normalize_segment(stage), cwd: cwd.clone(), pipeline });
            }
            if segments.len() - pipeline == 1 {
                cwd = next_cwd(&segments[pipeline].lower, cwd, base);
            }
        }
    }
    segments
}

/// What the guard knows about variables: the session's exports, then every
/// assignment and `for` list in the command. A value from a command
/// substitution is unknown.
fn collect_variables(command: &str, env: &BTreeMap<String, String>) -> HashMap<String, Value> {
    let mut vars: HashMap<String, Value> = HashMap::new();
    for (name, value) in env {
        if re!(r"^[A-Za-z_][A-Za-z0-9_]*$").is_match(name) {
            vars.insert(name.to_ascii_lowercase(), Value::List(vec![value.to_lowercase()]));
        }
    }
    let mut assigned: HashSet<String> = HashSet::new();
    let mut add = |name: &str, value: &str| {
        if matches!(vars.get(name), Some(Value::Unknown)) {
            return;
        }
        if value.contains("$(") || value.contains('`') {
            vars.insert(name.to_string(), Value::Unknown);
            return;
        }
        let value = value.trim_end_matches(';').to_string();
        // The first assignment replaces the exported value; later ones add to it.
        match vars.get_mut(name) {
            Some(Value::List(values)) if !assigned.insert(name.to_string()) => values.push(value),
            _ => {
                assigned.insert(name.to_string());
                vars.insert(name.to_string(), Value::List(vec![value]));
            }
        }
    };
    let assignment = re!(
        r"(?:^|[\s;&|(])(?:export\s+|local\s+|readonly\s+|declare\s+(?:-[a-z]+\s+)*)?([a-z_][a-z0-9_]*)=([^\s;&|)]*)"
    );
    for found in assignment.captures_iter(command) {
        add(&found[1], &found[2]);
    }
    for found in re!(r"\bfor\s+([a-z_][a-z0-9_]*)\s+in\s+(.*?)\s*(?:;|\bdo\b|$)").captures_iter(command) {
        for value in found[2].split(' ').filter(|word| !word.is_empty()) {
            add(&found[1], value);
        }
    }
    vars
}

/// A login's home directory.
pub fn home_for(user: &str) -> String {
    if user.is_empty() || user == "root" { "/root".into() } else { format!("/home/{user}") }
}

/// What the caller knows about the shell a command runs in.
#[derive(Clone, Debug, Default)]
pub struct Shell {
    pub cwd: Option<String>,
    pub home: String,
    pub env: BTreeMap<String, String>,
}

/// A refusal: every rule that matched, the first one first.
#[derive(Clone, Debug)]
pub struct Denial {
    pub rule: &'static str,
    pub title: &'static str,
    pub reason: &'static str,
    pub suggestion: &'static str,
    pub matches: Vec<(&'static str, &'static str)>,
}

/// Judge one command. `None` allows it.
pub fn evaluate(command: &str, shell: &Shell) -> Option<Denial> {
    if trim(command).is_empty() {
        return None;
    }
    let whole = normalize_segment(command);
    let home = if shell.home.starts_with('/') {
        trim_slash(&normalize_target_path(&shell.home.to_lowercase(), "/root")).to_string()
    } else {
        "/root".to_string()
    };
    let cwd = shell
        .cwd
        .as_deref()
        .filter(|cwd| cwd.starts_with('/'))
        .map(|cwd| trim_slash(&normalize_target_path(&cwd.to_lowercase(), &home)).to_string());
    let base = Base { vars: collect_variables(&whole, &shell.env), home };
    let segments = walk_segments(command, cwd, &base);
    let hits: Vec<&Rule> = RULES
        .iter()
        .filter(|rule| {
            segments.iter().enumerate().any(|(index, segment)| {
                let context = Context { base: &base, cwd: segment.cwd.as_deref(), prev: &segments[segment.pipeline..index] };
                (rule.test)(&segment.lower, &context)
            })
        })
        .collect();
    let primary = hits.first()?;
    Some(Denial {
        rule: primary.id,
        title: primary.title,
        reason: primary.reason,
        suggestion: primary.suggestion,
        matches: hits.iter().map(|rule| (rule.id, rule.title)).collect(),
    })
}

/// Whether an upload target is one of the unrecoverable destinations. Config
/// files under `/etc` (fstab included) stay writable. SFTP starts in `home`, so
/// a relative path is judged from there.
pub fn protected_write_path(path: &str, home: &str) -> Option<Denial> {
    let mut clean = normalize_target_path(path, home);
    if !clean.starts_with('/') {
        clean = normalize_target_path(&format!("{home}/{clean}"), home);
    }
    let deny = |rule, title, reason, suggestion| Some(Denial { rule, title, reason, suggestion, matches: vec![(rule, title)] });
    if is_writable_device(&clean) {
        return deny(
            "danger.write-device",
            "writes to a block device",
            "It overwrites the disk and its file systems; only a backup or a reinstall brings them back.",
            "Upload to a regular file. The user should write an image to a device by hand.",
        );
    }
    if re!(r"^/(?:boot|proc|sys)(?:/|$)").is_match(&clean) {
        return deny(
            "danger.write-system",
            "writes to a system path",
            "Overwriting files in /boot, /proc or /sys can keep the machine from booting or break the running kernel.",
            "These belong to the package manager; use a data directory or an ordinary configuration file.",
        );
    }
    if is_critical_file(trim_slash(&clean), true) {
        return deny(
            "danger.write-critical-file",
            "writes to an account file or a core program",
            "Replacing passwd, shadow, group, sudoers, or a core program or library breaks logins, sudo or every program at once.",
            "Change accounts with useradd, usermod, passwd or visudo; core programs and libraries belong to the package manager.",
        );
    }
    None
}

/// The model-facing text for a refused command. It names every rule that
/// matched, so the agent does not discover them one at a time.
pub fn format_denial(denial: &Denial, alias: &str) -> String {
    let others: Vec<String> = denial
        .matches
        .iter()
        .filter(|(rule, _)| *rule != denial.rule)
        .map(|(rule, title)| format!("{rule} ({title})"))
        .collect();
    let mut lines = vec![format!("[policy] refused on {alias}: {} ({})", denial.title, denial.rule)];
    if !others.is_empty() {
        lines.push(format!("Also: {}", others.join(", ")));
    }
    lines.push(format!("Why: {}", denial.reason));
    lines.push(format!("Instead: {}", denial.suggestion));
    lines.join("\n")
}

/// The model-facing text for a refused upload target.
pub fn format_path_denial(denial: &Denial, path: &str) -> String {
    format!("[policy] refused upload to {path}: {} ({})\nWhy: {}\nInstead: {}", denial.title, denial.rule, denial.reason, denial.suggestion)
}
