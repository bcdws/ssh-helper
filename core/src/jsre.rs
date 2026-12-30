//! Regular expressions with JavaScript's meaning of `\s \S \w \d \b`.
//!
//! The guard's patterns were written for JavaScript, where `\w`, `\d` and `\b`
//! are ASCII-only and `\s` is a fixed list. The `regex` crate makes them
//! Unicode-aware, so they are spelled out here instead. The crate matches in
//! linear time, so a long command can never exhaust a backtracking budget and
//! slip past the guard.

use regex::Regex;

const SPACE: &str = r"\t\n\x0B\x0C\r \u{A0}\u{1680}\u{2000}-\u{200A}\u{2028}\u{2029}\u{202F}\u{205F}\u{3000}\u{FEFF}";

fn translate(pattern: &str) -> String {
    let mut out = String::with_capacity(pattern.len() * 2);
    let mut in_class = false;
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                let next = chars.next().expect("a dangling backslash in a pattern");
                match (next, in_class) {
                    ('s', true) => out.push_str(SPACE),
                    ('s', false) => out.push_str(&format!("[{SPACE}]")),
                    ('S', false) => out.push_str(&format!("[^{SPACE}]")),
                    ('w', true) => out.push_str("0-9A-Za-z_"),
                    ('w', false) => out.push_str("[0-9A-Za-z_]"),
                    ('d', true) => out.push_str("0-9"),
                    ('d', false) => out.push_str("[0-9]"),
                    ('b', false) => out.push_str(r"(?-u:\b)"),
                    ('S' | 'b', true) => panic!("unsupported escape in a class"),
                    _ => {
                        out.push('\\');
                        out.push(next);
                    }
                }
            }
            '[' if !in_class => {
                in_class = true;
                out.push('[');
            }
            '[' => out.push_str(r"\["),
            ']' if in_class => {
                in_class = false;
                out.push(']');
            }
            _ => out.push(c),
        }
    }
    out
}

pub fn compile(pattern: &str) -> Regex {
    Regex::new(&translate(pattern)).unwrap_or_else(|error| panic!("bad pattern {pattern}: {error}"))
}

/// JavaScript's `\s`, also what `String.prototype.trim` strips.
pub fn is_space(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\u{B}' | '\u{C}' | '\r' | ' ' | '\u{A0}' | '\u{1680}' | '\u{2000}'..='\u{200A}'
        | '\u{2028}' | '\u{2029}' | '\u{202F}' | '\u{205F}' | '\u{3000}' | '\u{FEFF}')
}

pub fn trim(text: &str) -> &str {
    text.trim_matches(is_space)
}

/// `text.replace(/\s+/g, ' ')`
pub fn collapse(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = false;
    for c in text.chars() {
        if is_space(c) {
            if !space {
                out.push(' ');
            }
            space = true;
        } else {
            out.push(c);
            space = false;
        }
    }
    out
}

/// A pattern compiled once, on first use.
#[macro_export]
macro_rules! re {
    ($pattern:expr) => {{
        static RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| $crate::jsre::compile($pattern));
        &*RE
    }};
}
