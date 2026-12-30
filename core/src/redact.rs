//! Output redaction: anything a tool returns to an agent goes through here, so
//! a token printed by a command does not end up in a transcript.
//!
//! Placeholders are inert (redacting twice changes nothing) and the secret is
//! replaced in place. Every rule runs in linear time.

use crate::re;
use regex::{Captures, Regex};
use std::borrow::Cow;

fn uri_tail(text: &str) -> usize {
    text.trim_end_matches([',', '.', ';', '!', '?', ')', ']', '}', '>', '。', '，', '；', '：', '）', '】', '》']).len()
}

/// Whole private key blocks, and truncated ones: the header plus the base64
/// lines that follow it.
fn private_keys(text: &str) -> Cow<'_, str> {
    const LONGEST: usize = 65536;
    let mut out = String::new();
    let mut copied = 0;
    while let Some(header) = re!(r"-----BEGIN [A-Z ]*PRIVATE KEY-----").find_at(text, copied) {
        let body = header.end();
        let footer = re!(r"-----END [A-Z ]*PRIVATE KEY-----").find_at(text, body).filter(|footer| footer.start() - body <= LONGEST);
        let end = match footer {
            Some(footer) => footer.end(),
            None => {
                let rest = re!(r"^[^\n]*(?:\r?\n[ \t]*[A-Za-z0-9+/=]{16,}[ \t]*)*").find(&text[body..]);
                body + rest.map_or(0, |rest| rest.end())
            }
        };
        out.push_str(&text[copied..header.start()]);
        out.push_str("<redacted:private-key>");
        copied = end;
    }
    if copied == 0 {
        return Cow::Borrowed(text);
    }
    out.push_str(&text[copied..]);
    Cow::Owned(out)
}

fn key_label(key: &str) -> &'static str {
    let lower = key.to_ascii_lowercase();
    if lower.contains("token") {
        "token"
    } else if lower.contains("secret") {
        "secret"
    } else if lower.contains("pass") || lower.contains("pwd") {
        "password"
    } else if lower.contains("key") {
        "api-key"
    } else {
        "secret"
    }
}

/// `token=…`, `SECRET_KEY: …`, `{"api_key": "…"}`; the quotes are kept.
fn key_values(text: &str) -> Cow<'_, str> {
    let pattern = re!(
        r#"(?i)((?:[A-Za-z0-9]{1,32}[_-]?)?(?:token|apikey|api[_-]?key|secret|password|passwd|pwd)(?:[_-](?:key|token|secret|hash|salt|value|pass|password|pwd|access[_-]?key|private[_-]?key))?["']?\s*[=:]\s*)(?:"([^\s'"<>]{4,})"|'([^\s'"<>]{4,})'|([^\s'"<>]{4,}))"#
    );
    let mut out = String::new();
    let (mut copied, mut from) = (0, 0);
    while let Some(found) = pattern.captures_at(text, from) {
        let whole = found.get(0).expect("group 0");
        // The name must not start in the middle of a word.
        if text[..whole.start()].chars().next_back().is_some_and(|c| c.is_ascii_alphanumeric()) {
            from = whole.start() + text[whole.start()..].chars().next().map_or(1, char::len_utf8);
            continue;
        }
        let head = &found[1];
        let quote = if found.get(2).is_some() {
            "\""
        } else if found.get(3).is_some() {
            "'"
        } else {
            ""
        };
        let label = key_label(re!(r"[A-Za-z_-]+").find(head).map_or("secret", |name| name.as_str()));
        out.push_str(&text[copied..whole.start()]);
        out.push_str(&format!("{head}{quote}<redacted:{label}>{quote}"));
        copied = whole.end();
        from = whole.end();
    }
    if copied == 0 {
        return Cow::Borrowed(text);
    }
    out.push_str(&text[copied..]);
    Cow::Owned(out)
}

fn apply<'t>(text: Cow<'t, str>, pattern: &Regex, replace: impl Fn(&Captures) -> String) -> Cow<'t, str> {
    if !pattern.is_match(&text) {
        return text;
    }
    Cow::Owned(pattern.replace_all(&text, |found: &Captures| replace(found)).into_owned())
}

/// `text` with every credential replaced by `<redacted:kind>`.
pub fn redact(text: &str) -> String {
    let fixed = |name: &'static str| move |_: &Captures| format!("<redacted:{name}>");
    let out = private_keys(text);
    // Specific shapes run before the generic `key=value` rule, so a cloud key
    // in `GITHUB_TOKEN=…` is reported as what it is.
    let out = apply(out, re!(r#"\b(?:vless|vmess|trojan|ssr|ss|hysteria2?|tuic)://[^\s"'<>]+"#), |found| {
        format!("<redacted:proxy-uri>{}", &found[0][uri_tail(&found[0])..])
    });
    let out = apply(out, re!(r"\bAKIA[0-9A-Z]{16}\b"), fixed("aws-key"));
    let out = apply(out, re!(r"\bgh[pousr]_[A-Za-z0-9]{20,}\b"), fixed("github-token"));
    let out = apply(out, re!(r"\bsk-[A-Za-z0-9_-]{20,}\b"), fixed("openai-key"));
    let out = apply(out, re!(r"\bxox[baprs]-[A-Za-z0-9-]{10,}\b"), fixed("slack-token"));
    let out = apply(out, re!(r"(?i)\bBearer\s+[A-Za-z0-9._~+/=-]{8,}"), |_| "Bearer <redacted:bearer>".into());
    let out = apply(out, re!(r"\bBasic\s+([A-Za-z0-9+/=_-]{12,})"), |found| {
        // A plain lowercase word is prose, not a credential.
        if found[1].contains(|c: char| c.is_ascii_digit() || c.is_ascii_uppercase() || c == '=') {
            "Basic <redacted:basic>".into()
        } else {
            found[0].to_string()
        }
    });
    let out = apply(out, re!(r"\beyJ[A-Za-z0-9_-]*\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]*"), fixed("jwt"));
    let out = apply(out, re!(r"(?i)\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b"), fixed("uuid"));
    let out = apply(out, re!(r#"([A-Za-z][A-Za-z0-9+.-]{1,15}://)[^/\s:@'"<>]+:[^/\s@'"<>]+@"#), |found| {
        format!("{}<redacted:url-userinfo>@", &found[1])
    });
    // Subscription paths; the longer form needs a digit, so an ordinary
    // `/api/v1/notification-settings` stays readable.
    let out = apply(out, re!(r"/(subs?|subscribe|api|link)/((?:[A-Za-z0-9._~-]{1,15}/)*)([A-Za-z0-9._~-]{16,})"), |found| {
        if found[2].is_empty() || found[3].contains(|c: char| c.is_ascii_digit()) {
            format!("/{}/{}<redacted:url-path>", &found[1], &found[2])
        } else {
            found[0].to_string()
        }
    });
    let out = apply(
        out,
        re!(r#"(?i)([?&](?:token|access_token|api[_-]?key|apikey|auth|secret|password|passwd|pwd|key)=)[^&\s'"<>#]+"#),
        |found| format!("{}<redacted:url-query>", &found[1]),
    );
    key_values(&out).into_owned()
}

/// Redacted, on one line, at most `max` characters: for logs and lists.
pub fn one_line(text: &str, max: usize) -> String {
    let flat = crate::jsre::collapse(&redact(text));
    crate::jsre::trim(&flat).chars().take(max).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hides_credentials_and_keeps_the_rest() {
        for (text, expected) in [
            ("token=abcdef123 ok", "token=<redacted:token> ok"),
            ("{\"api_key\": \"abcdefgh\"}", "{\"api_key\": \"<redacted:api-key>\"}"),
            ("password=\"abcd\"token=\"efgh\"", "password=\"<redacted:password>\"token=\"<redacted:token>\""),
            ("Authorization: Bearer abc.def-123", "Authorization: Bearer <redacted:bearer>"),
            ("Basic authentication failed", "Basic authentication failed"),
            ("ssh://root:hunter2@192.0.2.1/x", "ssh://<redacted:url-userinfo>@192.0.2.1/x"),
            ("/api/v1/notification-settings", "/api/v1/notification-settings"),
            ("tail 中文 token", "tail 中文 token"),
            ("-----BEGIN RSA PRIVATE KEY-----\nAAAAAAAAAAAAAAAAAAAA\ncut", "<redacted:private-key>\ncut"),
        ] {
            assert_eq!(redact(text), expected);
            assert_eq!(redact(&redact(text)), expected, "redacting twice changes nothing");
        }
    }

    /// `REDACT_CORPUS=<file>`: `[[input, expected], …]` from another implementation.
    #[test]
    fn matches_a_given_corpus() {
        let Ok(file) = std::env::var("REDACT_CORPUS") else { return };
        let cases: Vec<(String, String)> = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
        let wrong: Vec<_> = cases.iter().filter(|(text, expected)| redact(text) != *expected).collect();
        for (text, expected) in wrong.iter().take(8) {
            println!("in:  {text:?}\nwant {expected:?}\ngot  {:?}\n", redact(text));
        }
        assert!(wrong.is_empty(), "{} of {} differ", wrong.len(), cases.len());
    }

    #[test]
    fn long_hostile_lines_stay_fast() {
        let started = std::time::Instant::now();
        for text in ["a".repeat(600_000), "-----BEGIN RSA PRIVATE KEY-----".repeat(5_000), "eyJ".repeat(200_000), "Atoken".repeat(50_000)] {
            redact(&text);
        }
        assert!(started.elapsed().as_secs() < 10, "took {:?}", started.elapsed());
    }
}
