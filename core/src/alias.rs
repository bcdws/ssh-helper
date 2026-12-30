//! "Did you mean …" for a mistyped host alias. The callers pass only the
//! aliases the agent may see, so a hidden host can never surface here.

fn squash(value: &str) -> Vec<char> {
    value.to_lowercase().chars().filter(|c| !matches!(c, '-' | '_' | '.') && !c.is_whitespace()).collect()
}

fn distance(a: &[char], b: &[char]) -> usize {
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut current = vec![i + 1];
        for (j, y) in b.iter().enumerate() {
            current.push((previous[j + 1] + 1).min(current[j] + 1).min(previous[j] + usize::from(x != y)));
        }
        previous = current;
    }
    previous[b.len()]
}

/// Lower is better; `None` is not similar enough.
fn score(input: &str, candidate: &str) -> Option<usize> {
    let wanted = squash(input);
    let target = squash(candidate);
    if wanted.is_empty() {
        return None;
    }
    if wanted == target {
        return Some(0);
    }
    let word: String = wanted.iter().collect();
    if wanted.len() >= 2 && candidate.to_lowercase().split(['-', '_', '.']).any(|segment| segment == word) {
        return Some(1);
    }
    if wanted.len() >= 3 && target.starts_with(&wanted) {
        return Some(2);
    }
    let edits = distance(&wanted, &target);
    (edits <= if wanted.len() <= 4 { 1 } else { 2 }).then_some(2 + edits)
}

pub fn unknown_host_message(alias: &str, known: &[String]) -> String {
    let mut scored: Vec<(usize, &String)> = known.iter().filter_map(|name| score(alias, name).map(|score| (score, name))).collect();
    scored.sort_by_key(|(score, _)| *score);
    let hint = if scored.is_empty() {
        String::new()
    } else {
        let names: Vec<String> = scored.iter().take(3).map(|(_, name)| format!("\"{name}\"")).collect();
        format!("; did you mean {}?", names.join(" or "))
    };
    let known = if known.is_empty() { "(none available)".to_string() } else { known.join(", ") };
    format!("unknown ssh host \"{alias}\"{hint}; known hosts: {known}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggests_the_likely_alias() {
        let known: Vec<String> = ["db_main", "db_replica", "web"].map(String::from).to_vec();
        assert!(unknown_host_message("dbmain", &known).contains("did you mean \"db_main\"?"));
        assert!(unknown_host_message("replica", &known).contains("did you mean \"db_replica\"?"));
        assert!(!unknown_host_message("zzzzzz", &known).contains("did you mean"));
        assert!(unknown_host_message("x", &[]).contains("(none available)"));
    }
}
