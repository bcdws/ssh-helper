//! The three tools: list the hosts, run a command, move a file.
//!
//! The agent knows the shell, so reading, searching and editing files go
//! through `ssh_run`. Every result is plain text, and says only what the agent
//! needs for its next step.

use crate::alias::unknown_host_message;
use crate::approvals::{Ask, Kind, spell_out};
use crate::core::Core;
use crate::deadline::deadline_for;
use crate::errors::{Code, Failure, Result};
use crate::policy;
use crate::pool::{Connection, Outcome, Request, Sink, Target};
use crate::transfer::{self, Direction, Transfer};
use crate::vault::ApprovalMode;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

pub const INSTRUCTIONS: &str = "\
SSH Helper works on the user's SSH hosts. ssh_hosts lists them; use these tools instead of a local ssh.
The user may have to approve an operation in the SSH Helper window. On [error: approval_pending] ask them to, then repeat the identical call; on [error: user_denied] stop and ask what they want.
A guard refuses only what would leave a machine unusable (system directories, disks, account files). Do not rephrase a refused command: explain it and let the user decide. In a delete target, write ${VAR:?} so an empty variable stops the command.
Credentials in output are replaced by <redacted:…>.";

/// Longest wait for the user when the client sets no limit.
const PATIENCE: Duration = Duration::from_secs(600);
/// Left of the client's limit to answer that nobody approved yet.
const ANSWER_MARGIN: Duration = Duration::from_secs(3);
const TRANSFER_TIMEOUT: Duration = Duration::from_secs(1800);
/// Bytes of each output stream in one result.
const OUTPUT_LIMIT: usize = 32768;

/// Who calls, and how long they wait.
pub struct Call {
    /// The MCP session: shell sessions and answers belong to it.
    pub caller: String,
    pub client: String,
    pub started: Instant,
    /// How long the client waits for a result.
    pub cap: Option<Duration>,
    pub cancel: CancellationToken,
    pub on_output: Option<Sink>,
}

impl Call {
    fn patience(&self) -> Duration {
        self.cap.map_or(PATIENCE, |cap| cap.saturating_sub(self.started.elapsed() + ANSWER_MARGIN).max(Duration::from_secs(1)))
    }

    fn remaining(&self) -> Option<Duration> {
        self.cap.map(|cap| cap.saturating_sub(self.started.elapsed()).max(Duration::from_secs(1)))
    }
}

/// Name, title and description of each tool, for the window.
pub fn shown() -> Value {
    let tools = definitions();
    tools.as_array().into_iter().flatten().map(|tool| json!({ "name": tool["name"], "title": tool["annotations"]["title"], "description": tool["description"] })).collect()
}

pub fn definitions() -> Value {
    json!([
        {
            "name": "ssh_hosts",
            "description": "List the SSH hosts: alias, address, state, the user's note, and how the last command or failed call ended.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": { "title": "List SSH hosts", "readOnlyHint": true, "openWorldHint": false }
        },
        {
            "name": "ssh_run",
            "description": "Run a shell command on a host. Each call is a fresh shell unless `session` is given. There is no terminal and no input. Also use it to read, search and edit files; long output is cut in the middle, so filter on the host. A non-zero exit ends with [exit code N], a failed call with [error: <code>].",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "host": { "type": "string", "description": "Host alias from ssh_hosts." },
                    "command": { "type": "string" },
                    "session": { "type": "string", "description": "Name of a session that keeps the working directory and exported variables between calls. Not with background." },
                    "expectedMs": { "type": "number", "description": "Estimated run time of slow work. The command is killed after 3 times this, at most 30 min; without it the limit is guessed from the command, often 90 s." },
                    "background": { "type": "boolean", "description": "Start detached and return its pid and log path at once: for daemons and long jobs, instead of a trailing &." }
                },
                "required": ["host", "command"]
            },
            "annotations": { "title": "Run remote command", "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": true }
        },
        {
            "name": "ssh_transfer",
            "description": "Copy one file between the user's computer and a host over SFTP. Missing parent directories are created; an existing file is replaced.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "direction": { "type": "string", "enum": ["upload", "download"], "description": "upload: localPath to remotePath; download: the other way." },
                    "host": { "type": "string", "description": "Host alias from ssh_hosts." },
                    "localPath": { "type": "string", "description": format!("Absolute path on the user's computer ({}).", std::env::consts::OS) },
                    "remotePath": { "type": "string", "description": "Absolute, or relative to the login's home (~/ works)." }
                },
                "required": ["direction", "host", "localPath", "remotePath"]
            },
            "annotations": { "title": "Transfer file", "readOnlyHint": false, "destructiveHint": true, "idempotentHint": true, "openWorldHint": true }
        }
    ])
}

/// Run one tool; None when there is no tool of that name.
pub async fn call(core: &Arc<Core>, name: &str, args: &Value, call: Call) -> Option<Result<String>> {
    core.touch();
    let result = match name {
        "ssh_hosts" => hosts(core, &call).await,
        "ssh_run" => run(core, args, call).await,
        "ssh_transfer" => transfer(core, args, call).await,
        _ => return None,
    };
    core.touch();
    Some(result)
}

fn text_arg<'a>(args: &'a Value, name: &str) -> Result<&'a str> {
    args[name].as_str().filter(|value| !value.trim().is_empty()).ok_or_else(|| Failure::invalid(format!("{name} is required")))
}

/// An argument that is left unread changes what the call does: with a made-up
/// `cwd`, the command would run in another directory than the agent thinks.
/// `ssh_hosts` is not checked: some clients send one to a tool that takes none.
fn known_args(tool: &str, args: &Value) -> Result<()> {
    let tools = definitions();
    let known = tools.as_array().into_iter().flatten().find(|one| one["name"] == tool).map(|one| &one["inputSchema"]["properties"]).and_then(Value::as_object);
    let Some(known) = known else { return Ok(()) };
    match args.as_object().into_iter().flatten().find(|(name, value)| !value.is_null() && !known.contains_key(*name)) {
        Some((name, _)) => {
            let names: Vec<&str> = known.keys().map(String::as_str).collect();
            Err(Failure::invalid(format!("nothing ran: {tool} has no argument \"{}\"; it takes {}", crate::redact::one_line(name, 60), names.join(", "))))
        }
        None => Ok(()),
    }
}

/// Some clients send a boolean as text.
fn flag(value: &Value) -> bool {
    value.as_bool().unwrap_or_else(|| value.as_str() == Some("true"))
}

/// A number, or one sent as text.
fn number(args: &Value, name: &str) -> Result<Option<f64>> {
    match &args[name] {
        Value::Null => Ok(None),
        Value::String(text) if text.trim().is_empty() => Ok(None),
        value => {
            let number = value.as_f64().or_else(|| value.as_str().and_then(|text| text.trim().parse().ok()));
            number.map(Some).ok_or_else(|| Failure::invalid(format!("nothing ran: {name} must be a number")))
        }
    }
}

/// Wait until the vault is open.
async fn unlocked(core: &Core, call: &Call, tool: &str, alias: &str, text: &str) -> Result<()> {
    if core.vault.is_unlocked() {
        return Ok(());
    }
    let (text, suspicious) = spell_out(text);
    let ask = Ask {
        kind: Kind::Unlock,
        client: call.client.clone(),
        alias: spell_out(alias).0,
        tool: tool.into(),
        key: format!("{tool}\0{alias}\0{text}"),
        text,
        note: String::new(),
        suspicious,
        caller: call.caller.clone(),
        host_id: String::new(),
    };
    core.approvals.request(ask, call.patience(), &call.cancel).await
}

struct Found {
    target: Target,
    remark: String,
}

/// A host the agent may use. A hidden one reads exactly like an unknown one.
fn find(core: &Core, alias: &str) -> Result<Found> {
    core.vault
        .read(|contents| {
            contents.hosts.iter().find(|host| host.alias == alias && !host.hidden).map_or_else(
                || {
                    let known: Vec<String> = contents.hosts.iter().filter(|host| !host.hidden).map(|host| host.alias.clone()).collect();
                    Err(Failure::new(Code::UnknownHost, unknown_host_message(alias, &known)))
                },
                |host| Ok(Found { target: core.target(contents, host), remark: host.remark.split_whitespace().collect::<Vec<_>>().join(" ") }),
            )
        })
        .map_err(|_| Failure::new(Code::UserDenied, "SSH Helper was locked"))?
}

struct Operation<'a> {
    tool: &'static str,
    alias: &'a str,
    /// What the user reads before allowing it.
    text: String,
    note: String,
}

/// Guard, then ask, then look at both again: the host, the session's directory
/// or the settings may have changed while the user was deciding.
async fn allowed(core: &Core, call: &Call, operation: &Operation<'_>, guard: impl Fn(&Arc<Connection>) -> Result<()>) -> Result<(Arc<Connection>, String)> {
    let found = find(core, operation.alias)?;
    let connection = core.pool.connection(found.target);
    guard(&connection)?;
    let mode = core.vault.read(|contents| contents.settings.approval).unwrap_or_default();
    if mode == ApprovalMode::Off {
        return Ok((connection, found.remark));
    }
    let (text, suspicious) = spell_out(&operation.text);
    let place = |target: &Target| (target.id.clone(), target.host.clone(), target.port, target.user.clone());
    let before = place(&connection.target);
    let ask = Ask {
        kind: Kind::Operation,
        client: call.client.clone(),
        alias: operation.alias.into(),
        tool: operation.tool.into(),
        text,
        note: operation.note.clone(),
        suspicious,
        caller: call.caller.clone(),
        host_id: before.0.clone(),
        key: format!("{}\0{before:?}\0{}\0{}", operation.tool, operation.text, operation.note),
    };
    core.approvals.request(ask, call.patience(), &call.cancel).await?;
    let found = find(core, operation.alias)?;
    if place(&found.target) != before {
        return Err(Failure::new(Code::Error, "the host was changed in SSH Helper while this call waited; nothing ran — call again"));
    }
    let connection = core.pool.connection(found.target);
    guard(&connection)?;
    Ok((connection, found.remark))
}

/// Record how a call on a host failed, for the window and for `ssh_hosts`.
fn failed(core: &Core, activity: u64, connection: Option<&Connection>, tool: &'static str, failure: Failure) -> Failure {
    core.activity.end(activity, failure.code.as_str(), &failure.message);
    if let Some(connection) = connection {
        connection.note_failure(tool, failure.code, &failure.message);
    }
    failure
}

fn with_note(alias: &str, remark: &str, body: String) -> String {
    if remark.is_empty() { body } else { format!("[note] {alias}: {remark}\n{body}") }
}

// ── ssh_hosts ───────────────────────────────────────────────────────────────

async fn hosts(core: &Core, call: &Call) -> Result<String> {
    unlocked(core, call, "ssh_hosts", "", "").await?;
    let hosts = core
        .vault
        .read(|contents| contents.hosts.iter().filter(|host| !host.hidden).cloned().collect::<Vec<_>>())
        .map_err(|_| Failure::new(Code::UserDenied, "SSH Helper was locked"))?;
    if hosts.is_empty() {
        return Ok("No hosts yet: the user can add them in SSH Helper.".into());
    }
    let lines = hosts.iter().map(|host| {
        let mut line = format!("- {} → {}@{}:{}", host.alias, host.user, host.host, host.port);
        if !host.remark.trim().is_empty() {
            line += &format!(" · note: {}", host.remark.split_whitespace().collect::<Vec<_>>().join(" "));
        }
        let Some(status) = core.pool.status(&host.id) else { return line };
        if status.state != "idle" {
            line += &format!(" [{}]", status.state);
        }
        if status.running > 0 {
            line += &format!("\n  running: {} command(s)", status.running);
        }
        if let Some((command, seconds)) = status.last_command {
            line += &format!("\n  last command ({seconds}s ago): {command}");
        }
        if let Some(error) = status.last_error {
            line += &format!("\n  not connected: {error}");
        }
        if let Some(failure) = status.last_failure {
            line += &format!("\n  last failed call ({}s ago): {} [{}] {}", failure.at.elapsed().as_secs(), failure.tool, failure.code.as_str(), failure.message);
        }
        line
    });
    Ok(lines.collect::<Vec<_>>().join("\n"))
}

// ── ssh_run ─────────────────────────────────────────────────────────────────

async fn run(core: &Arc<Core>, args: &Value, call: Call) -> Result<String> {
    const TOOL: &str = "ssh_run";
    known_args(TOOL, args)?;
    let (alias, command) = (text_arg(args, "host")?, text_arg(args, "command")?);
    let background = flag(&args["background"]);
    let session = match args["session"].as_str().map(str::trim) {
        Some("true") => Some("main"),
        Some("" | "false") => None,
        None if flag(&args["session"]) => Some("main"),
        name => name,
    };
    if background && session.is_some() {
        return Err(Failure::invalid("nothing ran: background starts a shell of its own, without the session's directory and variables; leave session out and cd inside the command"));
    }
    let expected_ms = number(args, "expectedMs")?;
    unlocked(core, &call, TOOL, alias, command).await?;
    find(core, alias)?;
    let activity = core.activity.start(&call.client, alias, TOOL, command);
    let operation = Operation {
        tool: TOOL,
        alias,
        text: command.into(),
        note: match session {
            _ if background => "后台运行".into(),
            Some(name) => format!("会话 {}", spell_out(name).0),
            None => String::new(),
        },
    };
    let guard = |connection: &Arc<Connection>| {
        let state = session.and_then(|name| connection.peek_session(&call.caller, name));
        let shell = policy::Shell {
            home: policy::home_for(&connection.target.user),
            cwd: state.as_ref().and_then(|state| state.cwd()),
            env: state.map(|state| state.variables()).unwrap_or_default(),
        };
        policy::evaluate(command, &shell).map_or(Ok(()), |denial| Err(Failure::new(Code::PolicyDenied, policy::format_denial(&denial, alias))))
    };
    let mut asked = scopeguard(core, activity);
    let (connection, remark) = match allowed(core, &call, &operation, guard).await {
        Ok(allowed) => allowed,
        Err(failure) => {
            asked.done();
            return Err(failed(core, activity, None, TOOL, failure));
        }
    };
    core.activity.running(activity);
    connection.note_command(command);
    let result = if background {
        start_background(&connection, command, &call).await
    } else {
        run_now(core, &connection, command, session, expected_ms, &call, activity).await
    };
    asked.done();
    match result {
        Ok((body, state)) => {
            if let Some((state, detail)) = state {
                core.activity.end(activity, state, &detail);
            }
            Ok(with_note(alias, &remark, body))
        }
        Err(failure) => Err(failed(core, activity, Some(&connection), TOOL, failure)),
    }
}

/// Marks an activity as cancelled when its call is dropped halfway.
struct Asked<'a> {
    core: &'a Core,
    activity: Option<u64>,
}

fn scopeguard(core: &Core, activity: u64) -> Asked<'_> {
    Asked { core, activity: Some(activity) }
}

impl Asked<'_> {
    fn done(&mut self) {
        self.activity = None;
    }
}

impl Drop for Asked<'_> {
    fn drop(&mut self) {
        if let Some(id) = self.activity {
            self.core.activity.end(id, Code::Cancelled.as_str(), "");
        }
    }
}

type Ended = Option<(&'static str, String)>;

async fn start_background(connection: &Arc<Connection>, command: &str, call: &Call) -> Result<(String, Ended)> {
    let started = connection.background(command, call.cancel.clone()).await?;
    let Some(pid) = started.pid else {
        let (printed, _) = started.outcome.stderr.text(2000);
        return Err(Failure::new(Code::Error, format!("the process may not have started\n{printed}")));
    };
    let log = started.log_path.unwrap_or_else(|| "(unknown)".into());
    let mut body = format!("[started] pid={pid}\n[log] {log}");
    if let Some(script) = started.script_path {
        body += &format!("\n[script] {script}");
    }
    Ok((body, Some(("ok", format!("pid {pid}, {log}")))))
}

fn ending(outcome: &Outcome) -> (Option<Code>, String) {
    if outcome.timed_out {
        (Some(Code::ExecTimeout), "killed at its deadline".into())
    } else if outcome.aborted {
        (Some(Code::Cancelled), "cancelled".into())
    } else if outcome.lost {
        (Some(Code::TransportLost), "the connection was lost".into())
    } else if let Some(signal) = &outcome.signal {
        (None, format!("killed by signal {signal}"))
    } else {
        (None, format!("exit code {}", outcome.exit_code.map_or("unknown".into(), |code| code.to_string())))
    }
}

fn state_of(outcome: &Outcome) -> (&'static str, String) {
    let (code, text) = ending(outcome);
    match code {
        Some(code) => (code.as_str(), text),
        None if outcome.exit_code == Some(0) => ("ok", String::new()),
        None => ("failed", text),
    }
}

async fn run_now(
    core: &Arc<Core>,
    connection: &Arc<Connection>,
    command: &str,
    session: Option<&str>,
    expected_ms: Option<f64>,
    call: &Call,
    activity: u64,
) -> Result<(String, Ended)> {
    let deadline = deadline_for(command, expected_ms);
    let timeout = Duration::from_millis(deadline.timeout_ms);
    // Connecting is not part of the command's deadline.
    tokio::select! {
        connected = connection.connect() => connected?,
        () = call.cancel.cancelled() => return Err(Failure::cancelled()),
    };
    let request = Request {
        timeout,
        limit: OUTPUT_LIMIT,
        cancel: call.cancel.clone(),
        detach_after: call.remaining().filter(|left| *left < timeout),
        on_output: call.on_output.clone(),
        on_end: Some(Box::new({
            let (core, connection) = (core.clone(), connection.clone());
            let short = crate::redact::one_line(command, 120);
            move |outcome| {
                let (state, detail) = state_of(&outcome);
                core.activity.end(activity, state, &detail);
                if state == "ok" {
                    connection.note_command(&format!("{short} — finished, exit code 0"));
                } else {
                    connection.note_failure("ssh_run", ending(&outcome).0.unwrap_or(Code::Error), &format!("{short} — answered early, then: {detail}"));
                }
            }
        })),
        ..Request::new(command)
    };
    let outcome = match session {
        Some(name) => connection.session(&call.caller, name).run(connection, request).await?,
        None => connection.exec(request).await?,
    };
    let (stdout, _) = outcome.stdout.text(OUTPUT_LIMIT);
    let (stderr, _) = outcome.stderr.text(OUTPUT_LIMIT);
    let mut body = stdout;
    let mut line = |text: &str| {
        if !body.is_empty() && !body.ends_with('\n') {
            body.push('\n');
        }
        body += text;
    };
    if !stderr.is_empty() {
        line(&format!("[stderr]\n{stderr}"));
    }
    if let (Some(name), Some(cwd)) = (session, &outcome.cwd) {
        line(&format!("[session {name}: {cwd}]"));
    }
    if outcome.detached {
        line("[still running: answered before your client gives up. It was not killed; do not repeat it, ssh_hosts shows how it ended. Use background:true for long work]");
        return Ok((body, None));
    }
    let (state, detail) = state_of(&outcome);
    if outcome.timed_out {
        connection.note_failure("ssh_run", Code::ExecTimeout, &format!("killed after {} ms", deadline.timeout_ms));
        line(&format!("[error: exec_timeout] killed after {} ms (3 × an estimate of {} ms); {}", deadline.timeout_ms, deadline.estimate_ms, Code::ExecTimeout.hint()));
    } else if state != "ok" {
        line(&format!("[{detail}]"));
    } else if body.is_empty() {
        body = "(no output)".into();
    }
    Ok((body, Some((state, detail))))
}

// ── ssh_transfer ────────────────────────────────────────────────────────────

async fn transfer(core: &Core, args: &Value, call: Call) -> Result<String> {
    const TOOL: &str = "ssh_transfer";
    known_args(TOOL, args)?;
    let direction = match args["direction"].as_str() {
        Some("upload") => Direction::Upload,
        Some("download") => Direction::Download,
        _ => return Err(Failure::invalid("direction must be \"upload\" or \"download\"")),
    };
    let (alias, local_text, remote) = (text_arg(args, "host")?, text_arg(args, "localPath")?, text_arg(args, "remotePath")?);
    let local = transfer::check_local_path(local_text, &core.dir)?;
    let (verb, text) = match direction {
        Direction::Upload => ("上传", format!("{local_text}\n→ {remote}")),
        Direction::Download => ("下载", format!("{remote}\n→ {local_text}")),
    };
    unlocked(core, &call, TOOL, alias, &text).await?;
    find(core, alias)?;
    let activity = core.activity.start(&call.client, alias, TOOL, &format!("{verb} {}", text.replace('\n', " ")));
    let mut asked = scopeguard(core, activity);
    let operation = Operation { tool: TOOL, alias, text, note: verb.into() };
    let guard = |connection: &Arc<Connection>| {
        let home = policy::home_for(&connection.target.user);
        match policy::protected_write_path(remote, &home).filter(|_| direction == Direction::Upload) {
            Some(denial) => Err(Failure::new(Code::PolicyDenied, policy::format_path_denial(&denial, remote))),
            None => Ok(()),
        }
    };
    let (connection, remark) = match allowed(core, &call, &operation, guard).await {
        Ok(allowed) => allowed,
        Err(failure) => {
            asked.done();
            return Err(failed(core, activity, None, TOOL, failure));
        }
    };
    core.activity.running(activity);
    let request = Transfer { direction, local, remote: transfer::from_home(remote), create_dirs: true, timeout: TRANSFER_TIMEOUT, cancel: call.cancel.clone() };
    let moved = transfer::run(&connection, request).await;
    asked.done();
    match moved {
        Ok(moved) => {
            let size = format!("{} bytes in {} ms", moved.bytes, moved.duration.as_millis());
            core.activity.end(activity, "ok", &size);
            Ok(with_note(alias, &remark, format!("{} {size}", if direction == Direction::Upload { "uploaded" } else { "downloaded" })))
        }
        Err(failure) => Err(failed(core, activity, Some(&connection), TOOL, failure)),
    }
}
