//! The guard gives the same verdicts as the implementation it was ported from.
//! `POLICY_CORPUS=<file>` compares another corpus of the same shape.

use serde::Deserialize;
use ssh_core::policy::{Shell, evaluate, format_denial, format_path_denial, protected_write_path};
use std::collections::BTreeMap;

#[derive(Deserialize)]
struct Corpus {
    commands: Vec<Case>,
    writes: Vec<WriteCase>,
}

#[derive(Deserialize)]
struct Case {
    command: String,
    cwd: Option<String>,
    home: Option<String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    /// Every rule that refuses it, in rule order; empty when it is allowed.
    rules: Vec<String>,
}

#[derive(Deserialize)]
struct WriteCase {
    path: String,
    home: Option<String>,
    rule: Option<String>,
}

#[test]
fn verdicts_match_the_corpus() {
    let file = std::env::var("POLICY_CORPUS").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/tests/policy_corpus.json").into());
    let corpus: Corpus = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    let mut wrong = Vec::new();
    for case in &corpus.commands {
        let shell = Shell { cwd: case.cwd.clone(), home: case.home.clone().unwrap_or("/root".into()), env: case.env.clone() };
        let rules: Vec<&str> = evaluate(&case.command, &shell).map_or(vec![], |denial| denial.matches.iter().map(|(rule, _)| *rule).collect());
        if rules != case.rules {
            wrong.push(format!("{:?} {shell:?}\n    expected {:?}\n    got      {rules:?}", case.command, case.rules));
        }
    }
    for case in &corpus.writes {
        let rule = protected_write_path(&case.path, case.home.as_deref().unwrap_or("/root")).map(|denial| denial.rule);
        if rule != case.rule.as_deref() {
            wrong.push(format!("write {:?}: expected {:?}, got {rule:?}", case.path, case.rule));
        }
    }
    assert!(wrong.is_empty(), "{} of {} differ:\n{}", wrong.len(), corpus.commands.len(), wrong[..wrong.len().min(15)].join("\n"));
}

#[test]
fn a_refusal_says_what_why_and_what_instead() {
    let shell = Shell { home: "/root".into(), ..Shell::default() };
    let text = format_denial(&evaluate("dd if=/dev/zero of=/dev/sda", &shell).unwrap(), "web-1");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], "[policy] refused on web-1: writes data straight to a device (danger.dd-device)");
    assert!(lines[1].starts_with("Also: danger.overwrite-device (") && lines[2].starts_with("Why: ") && lines[3].starts_with("Instead: "), "{text}");
    let text = format_path_denial(&protected_write_path("/etc/shadow", "/root").unwrap(), "/etc/shadow");
    assert!(text.starts_with("[policy] refused upload to /etc/shadow: writes to an account file"), "{text}");
}

/// A long command is still judged: padding must not exhaust a budget.
#[test]
fn a_long_command_is_still_judged() {
    let shell = Shell { home: "/root".into(), ..Shell::default() };
    let padding = "bash -c \"x\" 'a ".repeat(20_000);
    let started = std::time::Instant::now();
    assert!(evaluate(&format!("{padding}\nrm -rf /etc"), &shell).is_some());
    assert!(started.elapsed().as_secs() < 20, "took {:?}", started.elapsed());
}
