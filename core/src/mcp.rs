//! The MCP server: Streamable HTTP on 127.0.0.1, for clients that know the token.

use crate::core::Core;
use crate::pool::{Stream, lock};
use crate::tools::{self, Call};
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::{Request, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use subtle::ConstantTimeEq;
use tokio::sync::mpsc;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

/// Newest first; the first is offered to a client that asks for another one.
const VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
const BODY_MAX: usize = 8 * 1024 * 1024;
const SESSIONS_MAX: usize = 200;
const SESSION_HEADER: &str = "mcp-session-id";
const PING: Duration = Duration::from_secs(15);
const PROGRESS: Duration = Duration::from_secs(10);

struct Session {
    client: String,
    running: Mutex<HashMap<String, CancellationToken>>,
    /// Order of last use, to drop the oldest when there are too many.
    used: AtomicU64,
}

pub struct Mcp {
    core: Arc<Core>,
    /// SHA-256 of the token: known even while the vault is locked.
    token_hash: Mutex<String>,
    sessions: Mutex<HashMap<String, Arc<Session>>>,
    clock: AtomicU64,
}

pub fn hash_token(token: &str) -> String {
    format!("{:x}", Sha256::digest(token.as_bytes()))
}

/// How long clients that cannot be told to wait longer wait for one call.
fn default_cap(client: &str) -> Option<Duration> {
    let client = client.to_lowercase();
    let seconds = if client.contains("magpie") {
        45
    } else if ["codex", "cursor", "claude-ai", "claude.ai"].iter().any(|name| client.contains(name)) {
        50
    } else {
        return None;
    };
    Some(Duration::from_secs(seconds))
}

fn result(id: &Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn error(id: &Value, code: i32, message: impl Into<String>) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message.into() } })
}

fn tool_result(outcome: crate::errors::Result<String>) -> Value {
    match outcome {
        Ok(text) => json!({ "content": [{ "type": "text", "text": text }], "isError": false }),
        Err(failure) => json!({ "content": [{ "type": "text", "text": failure.text() }], "isError": true }),
    }
}

/// A web page must not reach this server, whatever name resolves to it.
fn is_local(value: &str) -> bool {
    let host = value.strip_prefix("http://").or_else(|| value.strip_prefix("https://")).unwrap_or(value);
    let host = host.rsplit_once(':').filter(|(_, port)| port.chars().all(|c| c.is_ascii_digit())).map_or(host, |(host, _)| host);
    matches!(host, "127.0.0.1" | "localhost")
}

fn header<'a>(headers: &'a HeaderMap, name: impl header::AsHeaderName) -> Option<&'a str> {
    headers.get(name).and_then(|value| value.to_str().ok())
}

fn plain(status: StatusCode, message: &'static str) -> Response {
    (status, message).into_response()
}

fn json_reply(value: &Value) -> Response {
    ([(header::CONTENT_TYPE, "application/json")], value.to_string()).into_response()
}

/// Keeps the last line a command printed, for progress messages.
#[derive(Default)]
struct Tail(Mutex<Vec<u8>>);

impl Tail {
    fn push(&self, bytes: &[u8]) {
        let mut kept = lock(&self.0);
        kept.extend_from_slice(bytes);
        let extra = kept.len().saturating_sub(4096);
        kept.drain(..extra);
    }

    fn line(&self) -> String {
        let text = String::from_utf8_lossy(&lock(&self.0)).into_owned();
        let clean = crate::re!(r"\x1b\[[0-?]*[ -/]*[@-~]").replace_all(&text, "");
        clean.split(['\r', '\n']).rev().map(|line| crate::redact::one_line(line, 160)).find(|line| !line.is_empty()).unwrap_or_default()
    }
}

impl Mcp {
    pub fn new(core: Arc<Core>, token_hash: String) -> Arc<Self> {
        Arc::new(Mcp { core, token_hash: Mutex::new(token_hash), sessions: Default::default(), clock: AtomicU64::new(0) })
    }

    /// A new token ends every session made with the old one.
    pub fn set_token_hash(&self, hash: String) {
        *lock(&self.token_hash) = hash;
        let ended: Vec<String> = lock(&self.sessions).keys().cloned().collect();
        for id in ended {
            self.end(&id);
        }
    }

    pub fn clients(&self) -> Vec<String> {
        let mut names: Vec<String> = lock(&self.sessions).values().map(|session| session.client.clone()).collect();
        names.sort();
        names.dedup();
        names
    }

    /// Serve until the task is aborted. Fails when the port is taken.
    pub async fn listen(self: &Arc<Self>, port: u16) -> std::io::Result<(u16, tokio::task::JoinHandle<()>)> {
        // Only this address: another machine cannot connect at all.
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
        let port = listener.local_addr()?.port();
        let router = Router::new().fallback(handle).with_state(self.clone());
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        Ok((port, task))
    }

    fn authorized(&self, headers: &HeaderMap) -> bool {
        let Some(token) = header(headers, header::AUTHORIZATION).and_then(|value| value.split_once(' ')) else { return false };
        let expected = lock(&self.token_hash).clone();
        token.0.eq_ignore_ascii_case("bearer") && !expected.is_empty() && bool::from(hash_token(token.1.trim()).as_bytes().ct_eq(expected.as_bytes()))
    }

    fn open(&self, params: &Value) -> String {
        let id = uuid::Uuid::new_v4().to_string();
        let name = params["clientInfo"]["name"].as_str().unwrap_or("").trim();
        let client = if name.is_empty() { "MCP".to_string() } else { crate::redact::one_line(name, 60) };
        let session = Arc::new(Session { client, running: Default::default(), used: AtomicU64::new(self.clock.fetch_add(1, Ordering::Relaxed)) });
        let oldest = {
            let mut sessions = lock(&self.sessions);
            sessions.insert(id.clone(), session);
            let idle = || sessions.iter().filter(|(_, session)| lock(&session.running).is_empty()).min_by_key(|(_, session)| session.used.load(Ordering::Relaxed));
            (sessions.len() > SESSIONS_MAX).then(|| idle().map(|(id, _)| id.clone())).flatten()
        };
        if let Some(oldest) = oldest {
            self.end(&oldest);
        }
        self.core.changed.notify_one();
        id
    }

    fn end(&self, id: &str) -> bool {
        let Some(session) = lock(&self.sessions).remove(id) else { return false };
        for (_, call) in lock(&session.running).drain() {
            call.cancel();
        }
        self.core.pool.release(id);
        self.core.approvals.forget(id);
        self.core.changed.notify_one();
        true
    }

    /// Everything but `tools/call`: no waiting, one answer or none.
    fn answer(&self, session: &Session, message: &Value) -> Option<Value> {
        let id = &message["id"];
        let Some(method) = message["method"].as_str() else {
            let is_response = message.get("result").is_some() || message.get("error").is_some();
            return (!is_response).then(|| error(id, -32600, "expected a JSON-RPC 2.0 message"));
        };
        if id.is_null() {
            if method == "notifications/cancelled"
                && let Some(call) = lock(&session.running).get(&message["params"]["requestId"].to_string())
            {
                call.cancel();
            }
            return None;
        }
        Some(match method {
            "ping" => result(id, json!({})),
            "tools/list" => result(id, json!({ "tools": tools::definitions() })),
            _ => error(id, -32601, format!("Method not found: {method}")),
        })
    }

    /// Run a tool, sending its events as they come. When the client goes away
    /// (`events` closes) the call is cancelled.
    async fn run(self: Arc<Self>, caller: String, session: Arc<Session>, message: Value, events: mpsc::Sender<Value>, cancel: CancellationToken) {
        let id = message["id"].clone();
        let params = &message["params"];
        let name = params["name"].as_str().unwrap_or("").to_string();
        let args = if params["arguments"].is_null() { json!({}) } else { params["arguments"].clone() };
        if !args.is_object() {
            let _ = events.send(error(&id, -32602, "tool arguments must be an object")).await;
            return;
        }
        let token = Some(&params["_meta"]["progressToken"]).filter(|token| token.is_string() || token.is_number()).cloned();
        let tail: Arc<Tail> = Default::default();
        let cap = match self.core.vault.read(|contents| contents.settings.max_call_seconds) {
            Ok(Some(seconds)) => (seconds > 0).then(|| Duration::from_secs(seconds.into())),
            _ => default_cap(&session.client),
        };
        let started = Instant::now();
        let call = Call {
            caller,
            client: session.client.clone(),
            started,
            cap,
            cancel: cancel.clone(),
            on_output: token.is_some().then(|| {
                let tail = tail.clone();
                Arc::new(move |_: Stream, bytes: &[u8]| tail.push(bytes)) as crate::pool::Sink
            }),
        };
        let key = id.to_string();
        lock(&session.running).insert(key.clone(), cancel.clone());
        let work = tools::call(&self.core, &name, &args, call);
        tokio::pin!(work);
        let mut beats = 0;
        let mut beat = tokio::time::interval_at(started + PROGRESS, PROGRESS);
        let outcome = loop {
            tokio::select! {
                outcome = &mut work => break outcome,
                () = events.closed(), if !cancel.is_cancelled() => cancel.cancel(),
                _ = beat.tick(), if token.is_some() => {
                    beats += 1;
                    let line = tail.line();
                    let message = format!("{name}: {}s{}{line}", started.elapsed().as_secs(), if line.is_empty() { "" } else { " · " });
                    let params = json!({ "progressToken": token, "progress": beats, "message": message });
                    let _ = events.try_send(json!({ "jsonrpc": "2.0", "method": "notifications/progress", "params": params }));
                }
            }
        };
        lock(&session.running).remove(&key);
        // A cancelled request gets no response.
        if !cancel.is_cancelled() {
            let reply = match outcome {
                Some(outcome) => result(&id, tool_result(outcome)),
                None => error(&id, -32602, format!("Unknown tool: {name}")),
            };
            let _ = events.send(reply).await;
        }
    }

    fn start(self: &Arc<Self>, caller: &str, session: &Arc<Session>, message: Value) -> mpsc::Receiver<Value> {
        let (sender, receiver) = mpsc::channel(16);
        tokio::spawn(self.clone().run(caller.to_string(), session.clone(), message, sender, CancellationToken::new()));
        receiver
    }

    async fn post(self: Arc<Self>, headers: HeaderMap, body: Body) -> Response {
        let Ok(bytes) = to_bytes(body, BODY_MAX).await else { return plain(StatusCode::PAYLOAD_TOO_LARGE, "request too large") };
        let Ok(message) = serde_json::from_slice::<Value>(&bytes) else {
            return (StatusCode::BAD_REQUEST, json_reply(&error(&Value::Null, -32700, "Parse error"))).into_response();
        };
        if message["method"] == "initialize" {
            let params = &message["params"];
            let version = VERSIONS.into_iter().find(|version| params["protocolVersion"] == **version).unwrap_or(VERSIONS[0]);
            let id = self.open(params);
            let reply = result(
                &message["id"],
                json!({
                    "protocolVersion": version,
                    "capabilities": { "tools": {} },
                    "serverInfo": { "name": "ssh-helper", "title": "SSH Helper", "version": env!("CARGO_PKG_VERSION") },
                    "instructions": tools::INSTRUCTIONS
                }),
            );
            return ([(SESSION_HEADER, id)], json_reply(&reply)).into_response();
        }
        let Some(caller) = header(&headers, SESSION_HEADER).map(str::to_string) else {
            return plain(StatusCode::BAD_REQUEST, "missing Mcp-Session-Id: initialize first");
        };
        // 404 tells the client to initialize again, as after a restart. Some
        // look for this code too, to tell it from a wrong address.
        let Some(session) = lock(&self.sessions).get(&caller).cloned() else {
            return (StatusCode::NOT_FOUND, json_reply(&error(&Value::Null, -32001, "Session not found"))).into_response();
        };
        session.used.store(self.clock.fetch_add(1, Ordering::Relaxed), Ordering::Relaxed);
        let is_call = |message: &Value| message["method"] == "tools/call" && !message["id"].is_null();
        if let Some(batch) = message.as_array() {
            let work = batch.iter().map(|message| {
                let running = is_call(message).then(|| self.start(&caller, &session, message.clone()));
                let quick = if running.is_none() { self.answer(&session, message) } else { None };
                async move {
                    let Some(mut events) = running else { return quick };
                    while let Some(event) = events.recv().await {
                        if !event["id"].is_null() {
                            return Some(event);
                        }
                    }
                    None
                }
            });
            let replies: Vec<Value> = futures_util::future::join_all(work).await.into_iter().flatten().collect();
            return if replies.is_empty() { StatusCode::ACCEPTED.into_response() } else { json_reply(&Value::Array(replies)) };
        }
        if is_call(&message) {
            return stream(self.start(&caller, &session, message));
        }
        match self.answer(&session, &message) {
            Some(reply) => json_reply(&reply),
            None => StatusCode::ACCEPTED.into_response(),
        }
    }
}

/// The events of one call as server-sent events, with a comment in between so
/// that nothing on the way closes a quiet connection.
fn stream(events: mpsc::Receiver<Value>) -> Response {
    let first = futures_util::stream::once(async { Ok::<_, Infallible>(": ok\n\n".to_string()) });
    let rest = futures_util::stream::unfold(events, |mut events| async {
        let text = match tokio::time::timeout(PING, events.recv()).await {
            Ok(Some(event)) => format!("event: message\ndata: {event}\n\n"),
            Ok(None) => return None,
            Err(_) => ": ping\n\n".to_string(),
        };
        Some((Ok(text), events))
    });
    let body = Body::from_stream(futures_util::StreamExt::chain(first, rest));
    ([(header::CONTENT_TYPE, "text/event-stream"), (header::CACHE_CONTROL, "no-cache")], body).into_response()
}

async fn handle(State(mcp): State<Arc<Mcp>>, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    if !header(&parts.headers, header::HOST).is_some_and(is_local) || parts.headers.get(header::ORIGIN).is_some_and(|origin| !origin.to_str().is_ok_and(is_local)) {
        return plain(StatusCode::FORBIDDEN, "only local requests are accepted");
    }
    if parts.uri.path() != "/mcp" {
        return plain(StatusCode::NOT_FOUND, "not found");
    }
    if !mcp.authorized(&parts.headers) {
        return ([(header::WWW_AUTHENTICATE, "Bearer")], plain(StatusCode::UNAUTHORIZED, "the token from SSH Helper is required")).into_response();
    }
    match parts.method {
        Method::POST => mcp.post(parts.headers, body).await,
        Method::DELETE => {
            let ended = header(&parts.headers, SESSION_HEADER).is_some_and(|id| mcp.end(id));
            if ended { StatusCode::NO_CONTENT.into_response() } else { plain(StatusCode::NOT_FOUND, "unknown session") }
        }
        _ => plain(StatusCode::METHOD_NOT_ALLOWED, "use POST"),
    }
}
