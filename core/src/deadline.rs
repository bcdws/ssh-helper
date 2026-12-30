//! Command deadlines: an estimate (the caller's, or one from the command's
//! shape) times a safety factor, clamped. A fixed timeout either kills a slow
//! deploy or makes a hung `ls` wait for minutes.

use crate::re;
use regex::Regex;
use std::sync::LazyLock;

const MULTIPLIER: f64 = 3.0;
const FLOOR_MS: f64 = 5_000.0;
const CEILING_MS: f64 = 1_800_000.0;
const FALLBACK_MS: f64 = 30_000.0;

/// Estimates by command shape, most specific first.
static BUCKETS: LazyLock<Vec<(f64, &'static str, &'static Regex)>> = LazyLock::new(|| {
    vec![
        (120_000.0, "network", re!(r"\b(?:curl|wget|git\s+(?:clone|fetch|pull)|dig|nslookup|host\s|ping|traceroute|mtr|openssl\s+s_client|nc\s|ncat|telnet|ncclient)\b")),
        (300_000.0, "certificate/proxy", re!(r"\b(?:certbot|acme\.sh|acme|lego\s|sing-box\s+(?:run|check|format|merge)|caddy\s+(?:reload|run|validate)|nginx\s+-t|haproxy\s+-c)\b")),
        (60_000.0, "docker inspect", re!(r"\bdocker\s+(?:logs|ps|inspect|stats|top|images|version|info)\b")),
        (900_000.0, "transfer/backup", re!(r"\b(?:rsync|scp|sftp|mysqldump|pg_dump|pg_basebackup|mongodump|mongorestore|tar\s+-?[a-z]*c[a-z]*f|tar\s+czf|zip\s+-r|unzip|restic|rclone|aws\s+s3)\b")),
        (600_000.0, "build/install", re!(r"\b(?:apt|apt-get|yum|dnf|zypper|apk\s+add|pacman|npm|pnpm|yarn|pip|pip3|uv\s+pip|make|cmake|cargo|go\s+build|mvn|gradle|docker\s+build|docker\s+compose\s+up|composer|bundle\s+install)\b")),
        (60_000.0, "service restart", re!(r"\b(?:systemctl\s+(?:restart|start|stop|reload|daemon-reload)|service\s+\S+\s+(?:restart|start|stop)|docker\s+(?:restart|stop|start)|supervisorctl\s+(?:restart|start|stop)|nginx\s+-s\s+reload)\b")),
        (30_000.0, "file operation", re!(r"\b(?:cp|mv|rm|mkdir|chmod|chown|ln|touch|gzip|gunzip|7z|find|locate|updatedb)\b")),
        (15_000.0, "read/filter", re!(r"\b(?:cat|head|tail|grep|egrep|zgrep|sed|awk|sort|uniq|wc|md5sum|sha256sum|stat|file|less|jq|diff)\b")),
        (5_000.0, "probe", re!(r"(?:^|[;&|]\s*)(?:ls|pwd|whoami|id|date|uptime|hostname|uname|df|du\s+-sh|free|ps|top\s+-b|ss|netstat|echo|printf|which|type|env|printenv|systemctl\s+(?:status|is-active)|journalctl[^|]*-n\s+\d+)\b")),
    ]
});

#[derive(Clone, Debug, PartialEq)]
pub struct Deadline {
    pub estimate_ms: u64,
    pub multiplier: u64,
    pub timeout_ms: u64,
    pub source: &'static str,
}

pub fn deadline_for(command: &str, expected_ms: Option<f64>) -> Deadline {
    let (estimate, source) = match expected_ms.filter(|ms| ms.is_finite() && *ms > 0.0) {
        Some(ms) => (ms, "expectedMs"),
        None => {
            let lower = command.to_lowercase();
            BUCKETS.iter().find(|(_, _, test)| test.is_match(&lower)).map_or((FALLBACK_MS, "fallback"), |(ms, label, _)| (*ms, *label))
        }
    };
    Deadline {
        estimate_ms: estimate.round() as u64,
        multiplier: MULTIPLIER as u64,
        timeout_ms: (estimate * MULTIPLIER).clamp(FLOOR_MS, CEILING_MS).round() as u64,
        source,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derives_and_clamps() {
        assert_eq!(deadline_for("ls -la", None).timeout_ms, 15_000);
        assert_eq!(deadline_for("apt-get install -y nginx", None).timeout_ms, 1_800_000);
        assert_eq!(deadline_for("./deploy", None).timeout_ms, 90_000);
        assert_eq!(deadline_for("./deploy", Some(1.0)).timeout_ms, 5_000);
        assert_eq!(deadline_for("ls", Some(1e12)).timeout_ms, 1_800_000);
        assert_eq!(deadline_for("ls", Some(f64::NAN)).source, "probe");
    }
}
