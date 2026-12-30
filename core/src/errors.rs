//! Structured failures: one stable code plus a one-line hint about what to do
//! next. An agent that only sees "timed out" cannot tell a dead network from a
//! bad key from its own client giving up.

use crate::policy::Denial;
use serde_json::{Value, json};

pub const ERROR_META_KEY: &str = "ssh-helper/error";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Code {
    PolicyDenied,
    UserDenied,
    ApprovalPending,
    UnknownHost,
    InvalidArgument,
    ConnectTimeout,
    ConnectionRefused,
    ClosedBeforeHandshake,
    HostUnreachable,
    AuthFailed,
    KeyUnusable,
    HostKeyMismatch,
    TransportLost,
    ExecTimeout,
    Cancelled,
    LocalPath,
    Error,
}

impl Code {
    pub fn as_str(self) -> &'static str {
        match self {
            Code::PolicyDenied => "policy_denied",
            Code::UserDenied => "user_denied",
            Code::ApprovalPending => "approval_pending",
            Code::UnknownHost => "unknown_host",
            Code::InvalidArgument => "invalid_argument",
            Code::ConnectTimeout => "connect_timeout",
            Code::ConnectionRefused => "connection_refused",
            Code::ClosedBeforeHandshake => "closed_before_handshake",
            Code::HostUnreachable => "host_unreachable",
            Code::AuthFailed => "auth_failed",
            Code::KeyUnusable => "key_unusable",
            Code::HostKeyMismatch => "host_key_mismatch",
            Code::TransportLost => "transport_lost",
            Code::ExecTimeout => "exec_timeout",
            Code::Cancelled => "cancelled",
            Code::LocalPath => "local_path",
            Code::Error => "error",
        }
    }

    /// The same call may succeed later, unchanged.
    pub fn retryable(self) -> bool {
        matches!(
            self,
            Code::ApprovalPending | Code::ConnectTimeout | Code::ClosedBeforeHandshake | Code::HostUnreachable | Code::TransportLost
        )
    }

    pub fn hint(self) -> String {
        match self {
            Code::PolicyDenied => "refused by the machine-destruction guard; do not rewrite it into an equivalent command — explain host, intent and impact, and let the user decide",
            Code::UserDenied => "the user refused this operation in SSH Helper; nothing ran — do not repeat or rewrite it, ask the user what they want instead",
            Code::ApprovalPending => "nothing ran: the request is still waiting in the SSH Helper window; tell the user to answer it there, then repeat the identical call — the answer applies to it",
            Code::UnknownHost => "use the alias the message suggests, or call ssh_hosts for the available aliases",
            Code::InvalidArgument => "fix the arguments and call again",
            Code::ConnectTimeout => "the SSH handshake did not finish in time (slow network, firewall dropping packets, or sshd overloaded); retry once, then check the network or ask the user",
            Code::ConnectionRefused => "nothing accepts SSH on that host:port; check that sshd runs and the port configured in SSH Helper",
            Code::ClosedBeforeHandshake => "the host accepted TCP but closed it before the SSH handshake, so the command never ran and a retry is safe; if it keeps happening the host is likely throttling or banning this client (sshd MaxStartups, fail2ban, firewall) or something other than sshd owns that port — wait a minute, then tell the user",
            Code::HostUnreachable => "the host name does not resolve or the network has no route to it; check the address, DNS, VPN or proxy",
            Code::AuthFailed => "the server rejected the key; the user has to check the key and the user name in SSH Helper — retrying will not help",
            Code::KeyUnusable => "the key configured for this host cannot be used; the user has to fix it in SSH Helper",
            Code::HostKeyMismatch => "the host key differs from the trusted one — possibly a reinstalled server, possibly a man-in-the-middle; the user has to review it in SSH Helper",
            Code::TransportLost => "the SSH connection dropped mid-call; the next call reconnects — check whether the command already ran before repeating it",
            Code::ExecTimeout => "the remote command hit its deadline and was killed; pass expectedMs for slow work, use background:true for daemons, or filter output remotely",
            Code::Cancelled => "the call was cancelled (usually the MCP client gave up waiting); the remote command may have started — inspect state before repeating it",
            Code::LocalPath => {
                let cwd = std::env::current_dir().map(|dir| dir.display().to_string()).unwrap_or_default();
                return format!(
                    "localPath is resolved on the machine running SSH Helper ({}), not on the agent's machine; cwd {cwd}; pass an absolute path valid there",
                    std::env::consts::OS
                );
            }
            Code::Error => "unexpected failure; read the message above",
        }
        .to_string()
    }
}

#[derive(Clone, Debug)]
pub struct Failure {
    pub code: Code,
    pub message: String,
    pub denial: Option<Box<Denial>>,
}

pub type Result<T> = std::result::Result<T, Failure>;

impl Failure {
    pub fn new(code: Code, message: impl Into<String>) -> Self {
        Failure { code, message: message.into(), denial: None }
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Failure::new(Code::InvalidArgument, message)
    }

    pub fn cancelled() -> Self {
        Failure::new(Code::Cancelled, "tool call aborted")
    }

    pub fn denied(denial: Denial, message: String) -> Self {
        Failure { code: Code::PolicyDenied, message, denial: Some(Box::new(denial)) }
    }

    /// The text the agent reads.
    pub fn text(&self) -> String {
        format!("{}\n[error: {}] {}", self.message, self.code.as_str(), self.code.hint())
    }

    pub fn meta(&self) -> Value {
        let mut meta = json!({
            "failureCode": self.code.as_str(),
            "hint": self.code.hint(),
            "retryable": self.code.retryable(),
        });
        if let Some(denial) = &self.denial {
            meta["rule"] = json!(denial.rule);
            meta["title"] = json!(denial.title);
            meta["reason"] = json!(denial.reason);
            meta["suggestion"] = json!(denial.suggestion);
            meta["matches"] = denial.matches.iter().map(|(rule, title)| json!({"rule": rule, "title": title})).collect();
        }
        json!({ ERROR_META_KEY: meta })
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for Failure {}
