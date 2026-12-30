//! One SSH connection per host, shared by every call on it.
//!
//! A connection opens on first use and again after a drop. Every command runs
//! in its own channel, so outputs never mix; a named session's directory and
//! exported variables live here and are replayed before its next command.

use crate::capture::{Capture, PID_REPORT, RemoteShell, Stderr};
use crate::errors::{Code, Failure, Result};
use crate::hostkey::{self, Verdict};
use crate::re;
use crate::redact::one_line;
use russh::client::{self, AuthResult, Handle, Msg};
use russh::keys::{Algorithm, PrivateKey, PrivateKeyWithHashAlg, PublicKeyOrCertificate};
use russh::{Channel, ChannelMsg, ChannelWriteHalf, Sig};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, oneshot};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const KEEPALIVE: Duration = Duration::from_secs(15);
/// Commands at the same time on one host; sshd allows 10 channels by default.
const MAX_CHANNELS: usize = 4;
/// How long a killed call waits for its channel to close before answering.
const KILL_GRACE: Duration = Duration::from_secs(2);
/// One session's saved state (directory and exported variables), in bytes.
const SESSION_STATE_MAX: usize = 65536;
const AGENT_KEYS_TRIED: usize = 5;

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}

fn random_hex(bytes: usize) -> String {
    let id = uuid::Uuid::new_v4().simple().to_string();
    id[..bytes * 2].to_string()
}

// ── what to connect to ──────────────────────────────────────────────────────

#[derive(Clone)]
pub enum Auth {
    Key(Arc<PrivateKey>),
    Agent,
    Password(Zeroizing<String>),
    /// The key is missing or does not open.
    Unusable(String),
}

#[derive(Clone)]
pub struct Target {
    pub id: String,
    pub alias: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub auth: Auth,
    /// The trusted host key.
    pub pin: Option<String>,
    /// Identifies the credentials, to notice a change.
    pub auth_id: String,
    /// The host this one is reached through, with a login of its own.
    pub jump: Option<Box<Target>>,
}

impl Target {
    /// The same machine, login and credentials: a live connection stays valid.
    fn same_as(&self, other: &Target) -> bool {
        self.host == other.host && self.port == other.port && self.user == other.user && self.auth_id == other.auth_id
            && match (&self.jump, &other.jump) {
                (None, None) => true,
                (Some(mine), Some(theirs)) => mine.id == theirs.id && mine.same_as(theirs),
                _ => false,
            }
    }

    /// The same host keys on every hop. One that was not known when this
    /// connection opened was remembered by it.
    fn trusts_like(&self, other: &Target, connected: bool) -> bool {
        (self.pin == other.pin || (self.pin.is_none() && connected))
            && match (&self.jump, &other.jump) {
                (Some(mine), Some(theirs)) => mine.trusts_like(theirs, connected),
                (mine, theirs) => mine.is_none() && theirs.is_none(),
            }
    }

    fn hops(&self) -> u32 {
        1 + self.jump.as_ref().map_or(0, |jump| jump.hops())
    }
}

/// Where the pool reports host keys and reads the ones already known.
pub trait HostKeys: Send + Sync {
    /// A host was reached for the first time with this key: remember it.
    fn pin(&self, host_id: &str, key: &str);
    fn known_hosts(&self) -> Option<PathBuf>;
}

/// A host key that was refused, waiting for the user to look at it.
#[derive(Clone, Debug, PartialEq)]
pub struct OfferedKey {
    /// The host it belongs to: the one called, or a jump host on the way.
    pub host_id: String,
    pub offered: String,
    pub expected: Vec<String>,
}

// ── one transport ───────────────────────────────────────────────────────────

#[derive(Default)]
struct Seen {
    /// Accepted keys of hosts that had none pinned, by host id.
    offered: Vec<(String, String)>,
    mismatch: Option<OfferedKey>,
}

struct Verifier {
    host_id: String,
    pinned: bool,
    trusted: Vec<String>,
    seen: Arc<Mutex<Seen>>,
}

impl client::Handler for Verifier {
    type Error = russh::Error;

    async fn check_server_key(&mut self, key: &PublicKeyOrCertificate) -> std::result::Result<bool, russh::Error> {
        // Certificates are never requested, so one here is not trusted.
        let PublicKeyOrCertificate::PublicKey { key, .. } = key else { return Ok(false) };
        let offered = hostkey::encode(key);
        let verdict = hostkey::judge(&offered, &self.trusted);
        let mut seen = lock(&self.seen);
        if let Verdict::Mismatch { expected } = verdict {
            seen.mismatch = Some(OfferedKey { host_id: self.host_id.clone(), offered, expected });
            return Ok(false);
        }
        if !self.pinned {
            seen.offered.push((self.host_id.clone(), offered));
        }
        Ok(true)
    }
}

struct Live {
    handle: Handle<Verifier>,
    /// The connections to the jump hosts, which carry this one.
    _hops: Vec<Handle<Verifier>>,
    since: Instant,
}

/// Which failure a transport error during the handshake is.
fn handshake_failure(error: &russh::Error) -> Code {
    use std::io::ErrorKind as Io;
    match error {
        russh::Error::HUP | russh::Error::Disconnect => Code::ClosedBeforeHandshake,
        russh::Error::ConnectionTimeout | russh::Error::KeepaliveTimeout | russh::Error::InactivityTimeout => Code::ConnectTimeout,
        russh::Error::IO(io) => match io.kind() {
            Io::ConnectionReset | Io::ConnectionAborted | Io::UnexpectedEof | Io::BrokenPipe => Code::ClosedBeforeHandshake,
            Io::TimedOut => Code::ConnectTimeout,
            _ => Code::Error,
        },
        _ => Code::Error,
    }
}

async fn agent_login(handle: &mut Handle<Verifier>, user: &str) -> Result<bool> {
    use russh::keys::agent::{AgentIdentity, client::AgentClient};
    let missing = || Failure::new(Code::KeyUnusable, "no ssh-agent is available on this computer");
    #[cfg(windows)]
    let mut agent = match AgentClient::connect_named_pipe(r"\\.\pipe\openssh-ssh-agent").await {
        Ok(agent) => agent.dynamic(),
        Err(_) => AgentClient::connect_pageant().await.map_err(|_| missing())?.dynamic(),
    };
    #[cfg(unix)]
    let mut agent = AgentClient::connect_env().await.map_err(|_| missing())?.dynamic();
    let identities = agent.request_identities().await.map_err(|_| missing())?;
    let keys: Vec<_> = identities
        .into_iter()
        .filter_map(|identity| match identity {
            AgentIdentity::PublicKey { key, .. } => Some(key),
            AgentIdentity::Certificate { .. } => None,
        })
        .take(AGENT_KEYS_TRIED)
        .collect();
    if keys.is_empty() {
        return Err(Failure::new(Code::KeyUnusable, "ssh-agent holds no key"));
    }
    for key in keys {
        let hash = match key.algorithm() {
            Algorithm::Rsa { .. } => handle.best_supported_rsa_hash().await.ok().flatten().flatten(),
            _ => None,
        };
        // An agent that declines one key may still hold the right one.
        if let Ok(result) = handle.authenticate_publickey_with(user, key, hash, &mut agent).await
            && result.success()
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Log in with a password. Many servers only ask for it through
/// keyboard-interactive, so that is tried next; a second secret (a one-time
/// code) cannot be answered from here.
async fn password_login(handle: &mut Handle<Verifier>, user: &str, password: &str) -> std::result::Result<bool, russh::Error> {
    use client::KeyboardInteractiveAuthResponse as Reply;
    use russh::MethodKind;
    match handle.authenticate_password(user, password).await? {
        AuthResult::Success => return Ok(true),
        AuthResult::Failure { remaining_methods, partial_success } => {
            if partial_success || !remaining_methods.contains(&MethodKind::KeyboardInteractive) {
                return Ok(false);
            }
        }
    }
    let mut reply = handle.authenticate_keyboard_interactive_start(user, None).await?;
    let mut answered = false;
    loop {
        reply = match reply {
            Reply::Success => return Ok(true),
            Reply::Failure { .. } => return Ok(false),
            Reply::InfoRequest { prompts, .. } => {
                let secret = prompts.iter().filter(|prompt| !prompt.echo).count();
                if secret > 1 || prompts.len() > secret || (secret == 1 && std::mem::replace(&mut answered, true)) {
                    return Ok(false);
                }
                handle.authenticate_keyboard_interactive_respond(vec![password.to_string(); secret]).await?
            }
        };
    }
}

async fn login(handle: &mut Handle<Verifier>, target: &Target) -> Result<()> {
    let lost = |error: russh::Error| Failure::new(handshake_failure(&error), error.to_string());
    let (accepted, what) = match &target.auth {
        Auth::Key(key) => {
            let hash = match key.algorithm() {
                Algorithm::Rsa { .. } => handle.best_supported_rsa_hash().await.ok().flatten().flatten(),
                _ => None,
            };
            let result = handle.authenticate_publickey(&target.user, PrivateKeyWithHashAlg::new(key.clone(), hash)).await.map_err(lost)?;
            (result.success(), "key")
        }
        Auth::Agent => (agent_login(handle, &target.user).await?, "key"),
        Auth::Password(password) => (password_login(handle, &target.user, password).await.map_err(lost)?, "password"),
        Auth::Unusable(reason) => return Err(Failure::new(Code::KeyUnusable, reason.clone())),
    };
    if accepted { Ok(()) } else { Err(Failure::new(Code::AuthFailed, format!("authentication failed: the server did not accept the {what}"))) }
}

async fn tcp_connect(target: &Target) -> Result<tokio::net::TcpStream> {
    let unresolved = || Failure::new(Code::HostUnreachable, format!("cannot resolve {}", target.host));
    let addresses: Vec<_> = tokio::net::lookup_host((target.host.as_str(), target.port)).await.map_err(|_| unresolved())?.collect();
    if addresses.is_empty() {
        return Err(unresolved());
    }
    let stream = tokio::net::TcpStream::connect(&addresses[..]).await.map_err(|error| {
        use std::io::ErrorKind as Io;
        let code = match error.kind() {
            Io::ConnectionRefused => Code::ConnectionRefused,
            Io::TimedOut => Code::ConnectTimeout,
            _ => Code::HostUnreachable,
        };
        Failure::new(code, error.to_string())
    })?;
    let _ = stream.set_nodelay(true);
    Ok(stream)
}

async fn handshake<S>(stream: S, target: &Target, known_hosts: Option<&Path>, seen: &Arc<Mutex<Seen>>) -> Result<Handle<Verifier>>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let trusted = hostkey::trusted_keys(target.pin.as_deref(), known_hosts, &target.host, target.port);
    let mut config = client::Config::default();
    config.keepalive_interval = Some(KEEPALIVE);
    config.keepalive_max = 4;
    config.preferred.key = hostkey::preferred_algorithms(&config.preferred.key, &trusted).into();
    let verifier = Verifier { host_id: target.id.clone(), pinned: target.pin.is_some(), trusted, seen: seen.clone() };
    client::connect_stream(Arc::new(config), stream, verifier).await.map_err(|error| {
        if lock(seen).mismatch.is_some() {
            return Failure::new(Code::HostKeyMismatch, "the host key differs from the trusted one");
        }
        Failure::new(handshake_failure(&error), error.to_string())
    })
}

/// A logged-in connection to `target`, followed by those to the jump hosts it
/// runs through. Every hop is verified and authenticated on its own.
fn open_transport<'a>(
    target: &'a Target,
    known_hosts: Option<&'a Path>,
    seen: Arc<Mutex<Seen>>,
) -> Pin<Box<dyn Future<Output = Result<Vec<Handle<Verifier>>>> + Send + 'a>> {
    Box::pin(async move {
        if let Auth::Unusable(reason) = &target.auth {
            return Err(Failure::new(Code::KeyUnusable, reason.clone()));
        }
        let (mut handle, hops) = match &target.jump {
            None => (handshake(tcp_connect(target).await?, target, known_hosts, &seen).await?, Vec::new()),
            Some(jump) => {
                // Which host that is stays out of the message: the agent may
                // not be allowed to see it.
                let hops = open_transport(jump, known_hosts, seen.clone())
                    .await
                    .map_err(|failure| Failure::new(failure.code, format!("the jump host cannot be used ({})", failure.code.as_str())))?;
                let channel = hops[0].channel_open_direct_tcpip(target.host.as_str(), target.port.into(), "127.0.0.1", 0).await.map_err(|_| {
                    Failure::new(Code::HostUnreachable, format!("the jump host could not reach {}:{}", target.host, target.port))
                })?;
                (handshake(channel.into_stream(), target, known_hosts, &seen).await?, hops)
            }
        };
        login(&mut handle, target).await?;
        let mut all = vec![handle];
        all.extend(hops);
        Ok(all)
    })
}

// ── one host ────────────────────────────────────────────────────────────────

#[derive(Clone, Debug)]
pub struct CallFailure {
    pub tool: &'static str,
    pub code: Code,
    pub message: String,
    pub at: Instant,
}

#[derive(Clone, Default)]
struct Stats {
    connecting: bool,
    connects: u64,
    last_error: Option<String>,
    last_code: Option<Code>,
    offered: Option<OfferedKey>,
    last_used: Option<Instant>,
    last_command: Option<(String, Instant)>,
    commands: u64,
    call_failures: u64,
    last_failure: Option<CallFailure>,
}

/// What the tools and the window show about one host.
#[derive(Clone)]
pub struct Status {
    pub state: &'static str,
    pub connected_seconds: u64,
    pub idle_seconds: Option<u64>,
    pub connects: u64,
    pub last_error: Option<String>,
    pub last_code: Option<Code>,
    pub offered: Option<OfferedKey>,
    pub last_command: Option<(String, u64)>,
    pub commands: u64,
    pub call_failures: u64,
    pub last_failure: Option<CallFailure>,
    pub sessions: Vec<(String, String)>,
    pub running: usize,
}

pub struct Connection {
    /// As it was when this opened; the host's name now is `alias`.
    pub target: Target,
    alias: Mutex<String>,
    keys: Arc<dyn HostKeys>,
    live: tokio::sync::Mutex<Option<Arc<Live>>>,
    /// A copy of `live` that status readers can see without waiting.
    current: Mutex<Option<Arc<Live>>>,
    stats: Mutex<Stats>,
    slots: Arc<Semaphore>,
    sessions: Mutex<BTreeMap<(String, String), Arc<Session>>>,
    closed: CancellationToken,
}

impl Connection {
    fn new(target: Target, keys: Arc<dyn HostKeys>) -> Arc<Self> {
        Arc::new(Connection {
            alias: Mutex::new(target.alias.clone()),
            target,
            keys,
            live: Default::default(),
            current: Default::default(),
            stats: Default::default(),
            slots: Arc::new(Semaphore::new(MAX_CHANNELS)),
            sessions: Default::default(),
            closed: CancellationToken::new(),
        })
    }

    fn describe(&self) -> String {
        format!("ssh host \"{}\" ({}@{}:{})", *lock(&self.alias), self.target.user, self.target.host, self.target.port)
    }

    /// The host has another name now; the old one is not mentioned any more.
    fn rename(&self, alias: &str) {
        if *lock(&self.alias) == alias {
            return;
        }
        let before = self.describe();
        *lock(&self.alias) = alias.into();
        let after = self.describe();
        let mut stats = lock(&self.stats);
        stats.last_error = stats.last_error.take().map(|error| error.replace(&before, &after));
        stats.last_failure = None;
    }

    fn touch(&self) {
        lock(&self.stats).last_used = Some(Instant::now());
    }

    pub fn is_connected(&self) -> bool {
        lock(&self.current).as_ref().is_some_and(|live| !live.handle.is_closed())
    }

    /// The transport, opened if needed; concurrent callers share one handshake.
    async fn ensure(&self) -> Result<Arc<Live>> {
        let mut slot = self.live.lock().await;
        if self.closed.is_cancelled() {
            return Err(Failure::new(Code::TransportLost, format!("{} was closed", self.describe())));
        }
        if let Some(live) = slot.as_ref().filter(|live| !live.handle.is_closed()) {
            return Ok(live.clone());
        }
        *slot = None;
        *lock(&self.current) = None;
        lock(&self.stats).connecting = true;
        // Runs when this caller is cancelled in the middle, too.
        struct Connecting<'a>(&'a Mutex<Stats>);
        impl Drop for Connecting<'_> {
            fn drop(&mut self) {
                lock(self.0).connecting = false;
            }
        }
        let connecting = Connecting(&self.stats);

        let seen: Arc<Mutex<Seen>> = Default::default();
        let known_hosts = self.keys.known_hosts();
        let opened = tokio::select! {
            opened = tokio::time::timeout(CONNECT_TIMEOUT * self.target.hops(), open_transport(&self.target, known_hosts.as_deref(), seen.clone())) =>
                opened.unwrap_or_else(|_| Err(Failure::new(Code::ConnectTimeout, "timed out while waiting for the SSH handshake"))),
            () = self.closed.cancelled() => Err(Failure::new(Code::TransportLost, "the connection was closed")),
        };
        drop(connecting);
        let mut stats = lock(&self.stats);
        match opened {
            Ok(mut hops) => {
                let handle = hops.remove(0);
                // Remembered only after the login worked: a machine that merely
                // answered at this address is not the user's host yet.
                for (host_id, offered) in lock(&seen).offered.drain(..) {
                    self.keys.pin(&host_id, &offered);
                }
                stats.connects += 1;
                stats.last_error = None;
                stats.last_code = None;
                stats.offered = None;
                stats.last_used = Some(Instant::now());
                let live = Arc::new(Live { handle, _hops: hops, since: Instant::now() });
                *slot = Some(live.clone());
                *lock(&self.current) = Some(live.clone());
                Ok(live)
            }
            Err(failure) => {
                let message = format!("{} failed: {}", self.describe(), failure.message);
                stats.last_error = Some(message.clone());
                stats.last_code = Some(failure.code);
                stats.offered = lock(&seen).mismatch.take();
                Err(Failure::new(failure.code, message))
            }
        }
    }

    /// Open the connection now, for the window's "test" button.
    pub async fn connect(&self) -> Result<Duration> {
        let started = Instant::now();
        self.ensure().await?;
        Ok(started.elapsed())
    }

    /// Forget a transport that turned out to be dead.
    async fn drop_live(&self, dead: &Arc<Live>) {
        let mut slot = self.live.lock().await;
        if slot.as_ref().is_some_and(|live| Arc::ptr_eq(live, dead)) {
            *slot = None;
            *lock(&self.current) = None;
        }
    }

    /// Close for good: running commands lose their channel, sessions their state.
    pub fn close(&self) {
        self.closed.cancel();
        lock(&self.sessions).clear();
        if let Some(live) = lock(&self.current).take() {
            tokio::spawn(async move {
                let _ = live.handle.disconnect(russh::Disconnect::ByApplication, "", "").await;
            });
        }
    }

    pub fn note_command(&self, text: &str) {
        let mut stats = lock(&self.stats);
        stats.commands += 1;
        stats.last_command = Some((one_line(text, 160), Instant::now()));
    }

    pub fn note_failure(&self, tool: &'static str, code: Code, message: &str) {
        let mut stats = lock(&self.stats);
        stats.call_failures += 1;
        stats.last_failure = Some(CallFailure { tool, code, message: one_line(message, 300), at: Instant::now() });
    }

    fn status(&self) -> Status {
        let stats = lock(&self.stats).clone();
        let since = lock(&self.current).as_ref().filter(|live| !live.handle.is_closed()).map(|live| live.since);
        Status {
            state: match (since, stats.connecting) {
                (Some(_), _) => "ready",
                (None, true) => "connecting",
                (None, false) if stats.last_error.is_some() => "down",
                (None, false) => "idle",
            },
            connected_seconds: since.map_or(0, |since| since.elapsed().as_secs()),
            idle_seconds: stats.last_used.map(|at| at.elapsed().as_secs()),
            connects: stats.connects,
            last_error: stats.last_error,
            last_code: stats.last_code,
            offered: stats.offered,
            last_command: stats.last_command.map(|(text, at)| (text, at.elapsed().as_secs())),
            commands: stats.commands,
            call_failures: stats.call_failures,
            last_failure: stats.last_failure,
            sessions: lock(&self.sessions).keys().map(|(owner, name)| (name.clone(), owner.clone())).collect(),
            running: MAX_CHANNELS - self.slots.available_permits(),
        }
    }

    // ── sessions ────────────────────────────────────────────────────────────

    /// The named session of one caller, created on first use. Two callers that
    /// both say `main` get two sessions.
    pub fn session(&self, owner: &str, name: &str) -> Arc<Session> {
        lock(&self.sessions).entry((owner.to_string(), name.to_string())).or_default().clone()
    }

    pub fn peek_session(&self, owner: &str, name: &str) -> Option<Arc<Session>> {
        lock(&self.sessions).get(&(owner.to_string(), name.to_string())).cloned()
    }

    fn release_sessions(&self, owner: &str) {
        lock(&self.sessions).retain(|(held_by, _), _| held_by != owner);
    }

    // ── files ───────────────────────────────────────────────────────────────

    /// An SFTP session on this connection.
    pub async fn sftp(&self) -> Result<russh_sftp::client::SftpSession> {
        const OPEN_TIMEOUT: Duration = Duration::from_secs(15);
        self.touch();
        let live = self.ensure().await?;
        let failed = |message: String| Failure::new(Code::TransportLost, format!("cannot open an SFTP session: {message}"));
        let open = async {
            let channel = live.handle.channel_open_session().await.map_err(|error| failed(error.to_string()))?;
            channel.request_subsystem(true, "sftp").await.map_err(|error| failed(error.to_string()))?;
            let config = russh_sftp::client::Config { request_timeout_secs: 30, max_concurrent_reads: 32, max_concurrent_writes: 32, ..Default::default() };
            russh_sftp::client::SftpSession::new_with_config(channel.into_stream(), config)
                .await
                .map_err(|error| Failure::new(Code::Error, format!("the host did not start SFTP: {error}")))
        };
        let opened = tokio::time::timeout(OPEN_TIMEOUT, open).await.unwrap_or_else(|_| Err(failed("timed out".into())));
        if live.handle.is_closed() {
            self.drop_live(&live).await;
        }
        opened
    }

    // ── commands ────────────────────────────────────────────────────────────

    /// Run one command in a channel of its own.
    ///
    /// Its deadline covers opening the channel, not the handshake. A command
    /// that never started because the shared connection was already dead is
    /// tried once more on a new one.
    pub async fn exec(self: &Arc<Self>, request: Request) -> Result<Outcome> {
        let cancel = request.cancel.clone();
        let permit = tokio::select! {
            permit = self.slots.clone().acquire_owned() => permit.expect("the semaphore is never closed"),
            () = cancel.cancelled() => return Err(Failure::cancelled()),
        };
        self.touch();
        let deadline = Instant::now() + request.timeout;
        let mut retried = false;
        let (live, channel) = loop {
            let live = tokio::select! {
                live = self.ensure() => live?,
                () = cancel.cancelled() => return Err(Failure::cancelled()),
            };
            let opened = tokio::select! {
                opened = live.handle.channel_open_session() => opened,
                () = cancel.cancelled() => return Err(Failure::cancelled()),
                () = tokio::time::sleep(CONNECT_TIMEOUT) => Err(russh::Error::ConnectionTimeout),
            };
            match opened {
                Ok(channel) => break (live, channel),
                Err(error @ russh::Error::ChannelOpenFailure(_)) => {
                    return Err(Failure::new(Code::Error, format!("{} refused a new channel: {error}", self.describe())));
                }
                Err(error) => {
                    self.drop_live(&live).await;
                    if std::mem::replace(&mut retried, true) {
                        return Err(Failure::new(Code::TransportLost, format!("{} is not connected: {error}", self.describe())));
                    }
                }
            }
        };
        let (answer, answered) = oneshot::channel();
        // The channel outlives this call when the caller is answered early.
        tokio::spawn(self.clone().drive(live, channel, request, deadline.max(Instant::now() + Duration::from_secs(1)), answer, permit));
        answered.await.unwrap_or_else(|_| Err(Failure::new(Code::Error, "the command's task stopped unexpectedly")))
    }

    async fn drive(
        self: Arc<Self>,
        live: Arc<Live>,
        channel: Channel<Msg>,
        mut request: Request,
        deadline: Instant,
        answer: oneshot::Sender<Result<Outcome>>,
        permit: OwnedSemaphorePermit,
    ) {
        let mut answer = Some(answer);
        let lost = || Failure::new(Code::TransportLost, format!("{}: the connection was lost while the command ran", self.describe()));
        let (mut channel, writer) = channel.split();
        if writer.exec(true, format!("{PID_REPORT}\n{}", request.command)).await.is_err() {
            self.drop_live(&live).await;
            if let Some(answer) = answer.take() {
                let _ = answer.send(Err(lost()));
            }
            return;
        }
        // Written while the output is read, under the same deadline: a host that
        // stopped responding never opens the window this waits for.
        let stdin = std::mem::take(&mut request.stdin).into_bytes();
        let feed = async {
            if !stdin.is_empty() {
                let _ = writer.data_bytes(stdin).await;
            }
            let _ = writer.eof().await;
        };
        tokio::pin!(feed);
        let mut feeding = true;

        let mut out = Outcome::new(request.limit);
        let mut stderr = Stderr::new(request.trailer.as_deref(), SESSION_STATE_MAX * 2);
        let mut closed = false;
        let mut refused = false;
        // Set once the command was told to stop: when to give up on its channel.
        let mut stopping: Option<Instant> = None;
        let detach_at = request.detach_after.map(|after| Instant::now() + after).filter(|at| *at < deadline);
        let far = Instant::now() + Duration::from_secs(365 * 86400);
        let emit = |stream: Stream, bytes: &[u8]| {
            if let Some(sink) = &request.on_output
                && !bytes.is_empty()
            {
                sink(stream, bytes);
            }
        };
        loop {
            tokio::select! {
                () = &mut feed, if feeding => feeding = false,
                message = channel.wait() => match message {
                    Some(ChannelMsg::Data { data }) => {
                        emit(Stream::Out, &data);
                        out.stdout.push(&data);
                    }
                    Some(ChannelMsg::ExtendedData { data, .. }) => {
                        let own = stderr.push(&data);
                        emit(Stream::Err, &own);
                        out.stderr.push(&own);
                    }
                    Some(ChannelMsg::ExitStatus { exit_status }) => out.exit_code = Some(exit_status),
                    Some(ChannelMsg::ExitSignal { signal_name, .. }) => out.signal = Some(signal_text(&signal_name)),
                    Some(ChannelMsg::Failure) => { refused = true; break }
                    Some(ChannelMsg::Close) => { closed = true; break }
                    Some(_) => {}
                    None => break,
                },
                () = tokio::time::sleep_until(deadline), if stopping.is_none() => {
                    out.timed_out = true;
                    stopping = Some(self.stop(&live, &writer, stderr.shell.clone()).await);
                }
                // A caller that was already answered has nothing left to cancel.
                () = request.cancel.cancelled(), if stopping.is_none() && answer.is_some() => {
                    out.aborted = true;
                    stopping = Some(self.stop(&live, &writer, stderr.shell.clone()).await);
                }
                () = tokio::time::sleep_until(detach_at.unwrap_or(far)), if detach_at.is_some() && stopping.is_none() && answer.is_some() => {
                    let mut early = out.clone();
                    early.detached = true;
                    if let Some(answer) = answer.take() {
                        let _ = answer.send(Ok(early));
                    }
                }
                () = tokio::time::sleep_until(stopping.unwrap_or(far)), if stopping.is_some() => {
                    let _ = writer.close().await;
                    break;
                }
            }
        }
        let own = stderr.finish();
        emit(Stream::Err, &own);
        out.stderr.push(&own);
        out.trailer = stderr.trailer();
        out.lost = !closed && !refused && stopping.is_none() && out.exit_code.is_none();
        self.touch();
        drop(permit);
        if out.lost {
            self.drop_live(&live).await;
        }
        match answer.take() {
            Some(answer) => {
                let result = if refused {
                    Err(Failure::new(Code::Error, format!("{} refused to run the command", self.describe())))
                } else if out.lost {
                    Err(lost())
                } else {
                    Ok(out)
                };
                let _ = answer.send(result);
            }
            None => {
                if let Some(ended) = request.on_end.take() {
                    ended(out);
                }
            }
        }
    }

    /// Kill the command and everything it started. A channel signal reaches
    /// only the shell, so the whole session is killed from a second channel.
    /// Returns when to stop waiting for the host to close the channel.
    ///
    /// The channel is not closed from this side here: russh forgets a channel
    /// it closed itself, and its end would never be seen.
    async fn stop(&self, live: &Arc<Live>, channel: &ChannelWriteHalf<Msg>, shell: Option<RemoteShell>) -> Instant {
        if let Some(shell) = shell.filter(|shell| shell.pid > 1) {
            let live = live.clone();
            tokio::spawn(async move {
                let _ = tokio::time::timeout(Duration::from_secs(5), async {
                    let mut killer = live.handle.channel_open_session().await?;
                    killer.exec(false, kill_script(&shell)).await?;
                    killer.eof().await?;
                    while let Some(message) = killer.wait().await {
                        if matches!(message, ChannelMsg::Close) {
                            break;
                        }
                    }
                    Ok::<(), russh::Error>(())
                })
                .await;
            });
        }
        let _ = channel.signal(Sig::KILL).await;
        Instant::now() + KILL_GRACE
    }

    /// Start a command detached and return at once.
    ///
    /// It runs through `setsid` from a private script, with its output going to
    /// a log file, so it survives this connection and nothing it prints can
    /// reach a later result. Both files stay on the host, and both paths are
    /// returned; this program removes neither.
    pub async fn background(self: &Arc<Self>, command: &str, cancel: CancellationToken) -> Result<Background> {
        let end = terminator(command);
        let alias: String = lock(&self.alias).chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '_' }).collect();
        let log = format!("{alias}-{}-{}.log", timestamp(), random_hex(3));
        let script = format!(
            r#"__sshh_umask=$(umask)
umask 077
__sshh_dir="${{SSH_HELPER_LOG_DIR:-${{HOME:-/root}}/.local/state/ssh-helper/logs}}"
mkdir -p "$__sshh_dir" 2>/dev/null && chmod 700 "$__sshh_dir" 2>/dev/null
__sshh_log="$__sshh_dir/{log}"
(umask 077; : >> "$__sshh_log") 2>/dev/null || true
__sshh_script="$__sshh_dir/.ssh-helper-run-{id}.sh"
cat > "$__sshh_script" <<'{end}'
{command}
{end}
chmod 700 "$__sshh_script" 2>/dev/null
umask "$__sshh_umask"
if command -v setsid >/dev/null 2>&1; then
  setsid "${{SHELL:-/bin/sh}}" "$__sshh_script" >> "$__sshh_log" 2>&1 < /dev/null &
else
  nohup "${{SHELL:-/bin/sh}}" "$__sshh_script" >> "$__sshh_log" 2>&1 < /dev/null &
fi
__sshh_pid=$!
printf 'pid=%s\nlog=%s\nscript=%s\n' "$__sshh_pid" "$__sshh_log" "$__sshh_script""#,
            id = random_hex(6),
        );
        let outcome = self.exec(Request { timeout: Duration::from_secs(15), limit: 4000, cancel, ..Request::new(script) }).await?;
        let (stdout, _) = outcome.stdout.text(4000);
        let field = |name: &str| stdout.lines().find_map(|line| line.strip_prefix(name)).map(|value| value.trim().to_string());
        Ok(Background { pid: field("pid=").and_then(|pid| pid.parse().ok()), log_path: field("log="), script_path: field("script="), outcome })
    }
}

pub struct Background {
    pub pid: Option<u32>,
    pub log_path: Option<String>,
    pub script_path: Option<String>,
    pub outcome: Outcome,
}

/// A heredoc terminator the command does not contain.
fn terminator(command: &str) -> String {
    loop {
        let candidate = format!("SSHH_EOF_{}", random_hex(8));
        if !command.contains(&candidate) {
            return candidate;
        }
    }
}

/// `2026-01-31_08-30-00`, in UTC.
fn timestamp() -> String {
    let seconds = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |now| now.as_secs());
    let (days, rest) = ((seconds / 86400) as i64, seconds % 86400);
    // Civil date from days since 1970 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (day, month) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}_{:02}-{:02}-{:02}", rest / 3600, rest / 60 % 60, rest % 60)
}

/// Kills the session of `shell`, unless its PID now belongs to another process:
/// a start time that no longer matches means the number was reused.
fn kill_script(shell: &RemoteShell) -> String {
    format!(
        r#"p={}
s='{}'
if [ -n "$s" ] && [ -r "/proc/$p/stat" ]; then
  [ "$(sed 's/.*) //' "/proc/$p/stat" 2>/dev/null | cut -d' ' -f20)" = "$s" ] || exit 0
fi
kill -KILL -- "-$p" 2>/dev/null
command -v pkill >/dev/null 2>&1 && pkill -KILL -s "$p" 2>/dev/null
exit 0"#,
        shell.pid, shell.start
    )
}

fn signal_text(signal: &Sig) -> String {
    match signal {
        Sig::Custom(name) => name.clone(),
        named => format!("{named:?}"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stream {
    Out,
    Err,
}

pub type Sink = Arc<dyn Fn(Stream, &[u8]) + Send + Sync>;

pub struct Request {
    pub command: String,
    pub stdin: String,
    pub timeout: Duration,
    pub limit: usize,
    /// Answer after this long with what there is, and let the command run on.
    pub detach_after: Option<Duration>,
    pub cancel: CancellationToken,
    /// Sees the command's own output as it arrives.
    pub on_output: Option<Sink>,
    /// Everything on stderr after this marker is returned as the trailer.
    pub trailer: Option<String>,
    /// How a command ended whose caller was answered early.
    pub on_end: Option<Box<dyn FnOnce(Outcome) + Send>>,
}

impl Request {
    pub fn new(command: impl Into<String>) -> Self {
        Request {
            command: command.into(),
            stdin: String::new(),
            timeout: Duration::from_secs(30),
            limit: 32768,
            detach_after: None,
            cancel: CancellationToken::new(),
            on_output: None,
            trailer: None,
            on_end: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Outcome {
    pub stdout: Capture,
    pub stderr: Capture,
    pub exit_code: Option<u32>,
    pub signal: Option<String>,
    pub timed_out: bool,
    pub aborted: bool,
    /// The caller was answered early; the command is still running.
    pub detached: bool,
    /// The connection dropped before the command ended.
    pub lost: bool,
    pub trailer: Option<String>,
    /// The session's directory after the command, for a session call.
    pub cwd: Option<String>,
}

impl Outcome {
    fn new(limit: usize) -> Self {
        Outcome {
            stdout: Capture::new(limit),
            stderr: Capture::new(limit),
            exit_code: None,
            signal: None,
            timed_out: false,
            aborted: false,
            detached: false,
            lost: false,
            trailer: None,
            cwd: None,
        }
    }
}

// ── sessions ────────────────────────────────────────────────────────────────

#[derive(Default, Clone)]
struct SessionState {
    cwd: Option<String>,
    /// `export -p` of the last command, without names that look like secrets.
    exports: String,
    /// The run this state came from: a late one never replaces a newer one.
    applied: u64,
}

/// A working directory and exported variables that carry over between calls.
///
/// There is no long-lived shell: one would share its output with everything
/// its commands start. The state is printed after each command, behind a random
/// marker at the end of stderr, and given back on stdin before the next one.
#[derive(Default)]
pub struct Session {
    turn: tokio::sync::Mutex<()>,
    started: AtomicU64,
    state: Arc<Mutex<SessionState>>,
}

impl Session {
    pub fn cwd(&self) -> Option<String> {
        lock(&self.state).cwd.clone()
    }

    /// The exported variables the next command starts with.
    pub fn variables(&self) -> BTreeMap<String, String> {
        parse_exports(&lock(&self.state).exports)
    }

    /// Run a command after the ones already queued in this session.
    pub async fn run(&self, connection: &Arc<Connection>, mut request: Request) -> Result<Outcome> {
        let cancel = request.cancel.clone();
        let _turn = tokio::select! {
            turn = self.turn.lock() => turn,
            () = cancel.cancelled() => return Err(Failure::cancelled()),
        };
        let run = self.started.fetch_add(1, Ordering::Relaxed) + 1;
        let marker = random_hex(8);
        let before = lock(&self.state).clone();
        if let Some(cwd) = &before.cwd {
            request.stdin = format!("{}\ncd {}\n", before.exports, quote(cwd));
        }
        request.command = session_script(&request.command, &marker, before.cwd.is_some());
        request.trailer = Some(format!("\n\x1eSSHH_STATE_{marker}\n"));
        let state = self.state.clone();
        let ended = request.on_end.take();
        request.on_end = Some(Box::new(move |outcome| {
            absorb(&state, outcome.trailer.as_deref(), run);
            if let Some(ended) = ended {
                ended(outcome);
            }
        }));
        let mut outcome = connection.exec(request).await?;
        absorb(&self.state, outcome.trailer.as_deref(), run);
        outcome.cwd = self.cwd();
        Ok(outcome)
    }
}

fn absorb(state: &Mutex<SessionState>, trailer: Option<&str>, run: u64) {
    let Some(trailer) = trailer else { return };
    let (cwd, exports) = trailer.split_once('\n').unwrap_or((trailer, ""));
    let cwd = cwd.trim_end_matches('\r');
    let mut state = lock(state);
    if cwd.starts_with('/') && run >= state.applied {
        *state = SessionState { cwd: Some(cwd.to_string()), exports: exports.to_string(), applied: run };
    }
}

fn session_script(command: &str, marker: &str, replay: bool) -> String {
    let end = terminator(command);
    // fd 9 keeps the channel's stderr for the state block even when the command
    // redirects its own; the command itself runs with it closed, so a process
    // left in the background cannot hold the channel open through it. The
    // replayed state comes on stdin, because the script is visible in `ps`.
    let replay = if replay { "eval \"$(cat)\" 2>/dev/null\n" } else { "" };
    format!(
        r#"exec 9>&2
{replay}eval "$(cat <<'{end}'
{command}
{end}
)" 9>&-
__sshh_rc=$?
{{ printf '\n\036SSHH_STATE_%s\n%s\n' '{marker}' "$PWD"; export -p 2>/dev/null | grep -Evi '(^|[ =])[A-Za-z0-9_]*(KEY|TOKEN|SECRET|PASS|CRED|AUTH)[A-Za-z0-9_]*='; }} 2>/dev/null | head -c {SESSION_STATE_MAX} >&9 2>/dev/null || true
exit $__sshh_rc"#
    )
}

/// `export -p` text (bash `declare -x`, dash `export`) as names and values.
fn parse_exports(text: &str) -> BTreeMap<String, String> {
    let mut variables = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim();
        let Some(found) = re!(r"^(?:declare\s+-[a-zA-Z-]*x[a-zA-Z-]*|export)\s+([A-Za-z_][A-Za-z0-9_]*)=(.*)$").captures(line) else { continue };
        let raw = &found[2];
        let value = if raw.len() >= 2 && raw.starts_with('\'') && raw.ends_with('\'') {
            raw[1..raw.len() - 1].replace(r"'\''", "'")
        } else if raw.len() >= 2 && raw.starts_with('"') && raw.ends_with('"') {
            re!(r#"\\(["\\$`])"#).replace_all(&raw[1..raw.len() - 1], "$1").into_owned()
        } else {
            raw.to_string()
        };
        variables.insert(found[1].to_string(), value);
    }
    variables
}

// ── the pool ────────────────────────────────────────────────────────────────

pub struct Pool {
    keys: Arc<dyn HostKeys>,
    connections: Mutex<HashMap<String, Arc<Connection>>>,
}

impl Pool {
    pub fn new(keys: Arc<dyn HostKeys>) -> Self {
        Pool { keys, connections: Default::default() }
    }

    /// The connection for a host. A changed address, login or key gets a new
    /// one; the old one is closed. Another name changes nothing.
    pub fn connection(&self, target: Target) -> Arc<Connection> {
        let mut connections = lock(&self.connections);
        if let Some(existing) = connections.get(&target.id) {
            let same_trust = existing.target.trusts_like(&target, existing.is_connected());
            if existing.target.same_as(&target) && same_trust {
                existing.rename(&target.alias);
                return existing.clone();
            }
            existing.close();
        }
        let connection = Connection::new(target.clone(), self.keys.clone());
        connections.insert(target.id.clone(), connection.clone());
        connection
    }

    pub fn status(&self, host_id: &str) -> Option<Status> {
        lock(&self.connections).get(host_id).map(|connection| connection.status())
    }

    pub fn rename(&self, host_id: &str, alias: &str) {
        if let Some(connection) = lock(&self.connections).get(host_id) {
            connection.rename(alias);
        }
    }

    pub fn close(&self, host_id: &str) {
        if let Some(connection) = lock(&self.connections).remove(host_id) {
            connection.close();
        }
    }

    pub fn close_all(&self) {
        for (_, connection) in lock(&self.connections).drain() {
            connection.close();
        }
    }

    /// Forget the sessions of a client that went away.
    pub fn release(&self, owner: &str) {
        for connection in lock(&self.connections).values() {
            connection.release_sessions(owner);
        }
    }

    pub fn running(&self) -> usize {
        lock(&self.connections).values().map(|connection| connection.status().running).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_exports_of_both_shells() {
        let vars = parse_exports("declare -x A=\"a \\\"b\\\" \\$c\"\nexport B='it'\\''s'\ndeclare -x C\nexport D=plain\nnoise\n");
        assert_eq!(vars["A"], "a \"b\" $c");
        assert_eq!(vars["B"], "it's");
        assert_eq!(vars["D"], "plain");
        assert_eq!(vars.len(), 3);
    }

    #[test]
    fn a_late_state_never_replaces_a_newer_one() {
        let state = Mutex::default();
        absorb(&state, Some("/two\nexport A=2\n"), 2);
        absorb(&state, Some("/one\n"), 1);
        absorb(&state, Some("not a path\n"), 3);
        assert_eq!(lock(&state).cwd.as_deref(), Some("/two"));
    }

    #[test]
    fn timestamps_are_calendar_dates() {
        assert!(re!(r"^20\d\d-[01]\d-[0-3]\d_[0-2]\d-[0-5]\d-[0-5]\d$").is_match(&timestamp()));
    }
}
