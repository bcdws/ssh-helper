//! Structured failures: one stable code plus a one-line hint about what to do
//! next. An agent that only sees "timed out" cannot tell a dead network from a
//! bad key from its own client giving up.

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
        self.describe().0
    }

    pub fn hint(self) -> String {
        if self != Code::LocalPath {
            return self.describe().1.to_string();
        }
        let cwd = std::env::current_dir().map(|dir| dir.display().to_string()).unwrap_or_default();
        format!(
            "localPath is resolved on the machine running SSH Helper ({}), not on the agent's machine; cwd {cwd}; pass an absolute path valid there",
            std::env::consts::OS
        )
    }

    /// Its name, and what to do about it.
    fn describe(self) -> (&'static str, &'static str) {
        match self {
            Code::PolicyDenied => ("policy_denied", "refused by the machine-destruction guard; do not rewrite it into an equivalent command — explain host, intent and impact, and let the user decide"),
            Code::UserDenied => ("user_denied", "the user refused this operation in SSH Helper; nothing ran — do not repeat or rewrite it, ask the user what they want instead"),
            Code::ApprovalPending => ("approval_pending", "nothing ran: the request is still waiting in the SSH Helper window; tell the user to answer it there, then repeat the identical call — the answer applies to it"),
            Code::UnknownHost => ("unknown_host", "use the alias the message suggests, or call ssh_hosts for the available aliases"),
            Code::InvalidArgument => ("invalid_argument", "fix the arguments and call again"),
            Code::ConnectTimeout => ("connect_timeout", "the SSH handshake did not finish in time (slow network, firewall dropping packets, or sshd overloaded); retry once, then check the network or ask the user"),
            Code::ConnectionRefused => ("connection_refused", "nothing accepts SSH on that host:port; check that sshd runs and the port configured in SSH Helper"),
            Code::ClosedBeforeHandshake => ("closed_before_handshake", "the host accepted TCP but closed it before the SSH handshake, so the command never ran and a retry is safe; if it keeps happening the host is likely throttling or banning this client (sshd MaxStartups, fail2ban, firewall) or something other than sshd owns that port — wait a minute, then tell the user"),
            Code::HostUnreachable => ("host_unreachable", "the host name does not resolve or the network has no route to it; check the address, DNS, VPN or proxy"),
            Code::AuthFailed => ("auth_failed", "the server rejected the login; the user has to check the user name and the key or password in SSH Helper — retrying will not help"),
            Code::KeyUnusable => ("key_unusable", "the key configured for this host cannot be used; the user has to fix it in SSH Helper"),
            Code::HostKeyMismatch => ("host_key_mismatch", "the host key differs from the trusted one — possibly a reinstalled server, possibly a man-in-the-middle; the user has to review it in SSH Helper"),
            Code::TransportLost => ("transport_lost", "the SSH connection dropped mid-call; the next call reconnects — check whether the command already ran before repeating it"),
            Code::ExecTimeout => ("exec_timeout", "the remote command hit its deadline and was killed; pass expectedMs for slow work, use background:true for daemons, or filter output remotely"),
            Code::Cancelled => ("cancelled", "the call was cancelled (usually the MCP client gave up waiting); the remote command may have started — inspect state before repeating it"),
            Code::LocalPath => ("local_path", ""),
            Code::Error => ("error", "unexpected failure; read the message above"),
        }
    }
}

#[derive(Clone, Debug, thiserror::Error)]
#[error("{message}")]
pub struct Failure {
    pub code: Code,
    pub message: String,
}

pub type Result<T> = std::result::Result<T, Failure>;

impl Failure {
    pub fn new(code: Code, message: impl Into<String>) -> Self {
        Failure { code, message: message.into() }
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Failure::new(Code::InvalidArgument, message)
    }

    pub fn cancelled() -> Self {
        Failure::new(Code::Cancelled, "tool call aborted")
    }

    /// The text the agent reads.
    pub fn text(&self) -> String {
        format!("{}\n[error: {}] {}", self.message, self.code.as_str(), self.code.hint())
    }
}
