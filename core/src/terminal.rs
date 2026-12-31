//! Terminals the user opens in the window: a shell on a host, in a channel of
//! the host's connection. They end when that closes, so locking ends them.
//!
//! Only the window reaches them. The MCP server has no way in, and nothing of
//! what is typed or shown is kept or logged.

use crate::pool::lock;
use russh::client::Msg;
use russh::{Channel, ChannelMsg};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use tokio::sync::{Semaphore, mpsc};
use tokio_util::sync::CancellationToken;

/// With the agents' commands on the same host they stay below the 10 channels
/// sshd allows on one connection by default.
pub const MOST: usize = 5;
/// Output in one message, in bytes.
const PIECE: usize = 32 * 1024;
/// Messages the window has not taken yet. The rest waits on the host, so a
/// flood of output fills no memory here, and Ctrl+C still gets through.
const AHEAD: usize = 8;

enum Input {
    Text(String),
    Size(u32, u32),
}

struct Open {
    input: mpsc::UnboundedSender<Input>,
    taken: Arc<Semaphore>,
    closed: CancellationToken,
}

#[derive(Default)]
pub struct Terminals {
    open: Arc<Mutex<HashMap<u64, Open>>>,
    window: OnceLock<mpsc::UnboundedSender<Value>>,
}

/// How a terminal ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// The shell did, with its exit code; none when a signal ended it.
    Exit(Option<u32>),
    /// The connection did.
    Lost,
    /// The window closed it.
    Closed,
}

/// A terminal's place among the open ones, until this is dropped.
pub struct Session {
    id: u64,
    open: Arc<Mutex<HashMap<u64, Open>>>,
    window: Option<mpsc::UnboundedSender<Value>>,
    input: mpsc::UnboundedReceiver<Input>,
    taken: Arc<Semaphore>,
    closed: CancellationToken,
}

impl Drop for Session {
    fn drop(&mut self) {
        lock(&self.open).remove(&self.id);
    }
}

impl Terminals {
    /// Where their output goes.
    pub fn show_in(&self, window: mpsc::UnboundedSender<Value>) {
        let _ = self.window.set(window);
    }

    /// None when there are too many, or one with that id.
    pub fn reserve(&self, id: u64) -> Option<Session> {
        let mut open = lock(&self.open);
        if open.len() >= MOST || open.contains_key(&id) {
            return None;
        }
        let (typed, input) = mpsc::unbounded_channel();
        let (taken, closed) = (Arc::new(Semaphore::new(AHEAD)), CancellationToken::new());
        open.insert(id, Open { input: typed, taken: taken.clone(), closed: closed.clone() });
        Some(Session { id, open: self.open.clone(), window: self.window.get().cloned(), input, taken, closed })
    }

    pub fn input(&self, id: u64, text: &str) {
        self.send(id, Input::Text(text.into()));
    }

    pub fn resize(&self, id: u64, cols: u32, rows: u32) {
        self.send(id, Input::Size(cols, rows));
    }

    fn send(&self, id: u64, input: Input) {
        if let Some(open) = lock(&self.open).get(&id) {
            let _ = open.input.send(input);
        }
    }

    /// The window showed one message of output.
    pub fn taken(&self, id: u64) {
        if let Some(open) = lock(&self.open).get(&id) {
            open.taken.add_permits(1);
        }
    }

    pub fn close(&self, id: u64) {
        if let Some(open) = lock(&self.open).get(&id) {
            open.closed.cancel();
        }
    }

    pub fn close_all(&self) {
        for open in lock(&self.open).values() {
            open.closed.cancel();
        }
    }
}

impl Session {
    fn tell(&self, what: Value) {
        if let Some(window) = &self.window {
            let mut data = what;
            data["term"] = json!(self.id);
            let _ = window.send(json!({ "event": "terminal", "data": data }));
        }
    }

    /// Carries what is typed and shown until the terminal ends.
    pub async fn run(mut self, channel: Channel<Msg>) -> End {
        let (mut reader, writer) = channel.split();
        let (_, nothing) = mpsc::unbounded_channel();
        let mut input = std::mem::replace(&mut self.input, nothing);
        // Written while the output is read: a program that takes no input, or
        // a host that stopped answering, holds this up.
        let typing = async {
            while let Some(next) = input.recv().await {
                let sent = match next {
                    Input::Text(text) => writer.data_bytes(text.into_bytes()).await,
                    Input::Size(cols, rows) => writer.window_change(cols, rows, 0, 0).await,
                };
                if sent.is_err() {
                    break;
                }
            }
        };
        tokio::pin!(typing);
        let mut can_type = true;
        let mut ready = false;
        let mut exit = None;
        let mut bytes = Vec::new();
        let end = loop {
            tokio::select! {
                () = self.closed.cancelled() => break End::Closed,
                () = &mut typing, if can_type => can_type = false,
                permit = self.taken.acquire(), if !ready => {
                    permit.expect("the semaphore is never closed").forget();
                    ready = true;
                }
                message = reader.wait(), if ready => match message {
                    Some(ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. }) => {
                        for piece in data.chunks(PIECE) {
                            bytes.extend_from_slice(piece);
                            let text = take_text(&mut bytes);
                            if text.is_empty() {
                                continue;
                            }
                            if !std::mem::take(&mut ready) {
                                tokio::select! {
                                    permit = self.taken.acquire() => permit.expect("the semaphore is never closed").forget(),
                                    () = self.closed.cancelled() => break,
                                }
                            }
                            self.tell(json!({ "text": text }));
                        }
                    }
                    Some(ChannelMsg::ExitStatus { exit_status }) => exit = Some(End::Exit(Some(exit_status))),
                    Some(ChannelMsg::ExitSignal { .. }) => exit = Some(End::Exit(None)),
                    Some(ChannelMsg::Close) => break exit.unwrap_or(End::Exit(None)),
                    Some(_) => {}
                    None => break exit.unwrap_or(End::Lost),
                }
            }
        };
        let end = if self.closed.is_cancelled() { End::Closed } else { end };
        match end {
            End::Closed => drop(writer.close().await),
            End::Exit(code) => self.tell(json!({ "end": { "lost": false, "code": code } })),
            End::Lost => self.tell(json!({ "end": { "lost": true, "code": null } })),
        }
        end
    }
}

/// The text `bytes` hold so far. A character cut off at their end stays in
/// them for the rest of it to come; what is no UTF-8 is replaced.
fn take_text(bytes: &mut Vec<u8>) -> String {
    let mut text = String::new();
    let mut rest = &bytes[..];
    loop {
        match std::str::from_utf8(rest) {
            Ok(valid) => {
                text.push_str(valid);
                rest = &[];
                break;
            }
            Err(error) => {
                let (valid, after) = rest.split_at(error.valid_up_to());
                text.push_str(&String::from_utf8_lossy(valid));
                rest = after;
                let Some(wrong) = error.error_len() else { break };
                text.push('\u{fffd}');
                rest = &rest[wrong..];
            }
        }
    }
    *bytes = rest.to_vec();
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_character_cut_in_two_is_put_together() {
        let all = "终端 ok".as_bytes();
        for cut in 0..=all.len() {
            let mut bytes = all[..cut].to_vec();
            let mut text = take_text(&mut bytes);
            assert!(bytes.len() < 4);
            bytes.extend_from_slice(&all[cut..]);
            text += &take_text(&mut bytes);
            assert_eq!((text.as_str(), bytes.len()), ("终端 ok", 0), "cut at {cut}");
        }
        let mut bytes = b"a\xff\xfeb\xe7".to_vec();
        assert_eq!(take_text(&mut bytes), "a\u{fffd}\u{fffd}b");
        assert_eq!(bytes, b"\xe7");
    }

    #[test]
    fn only_so_many_at_once() {
        let terminals = Terminals::default();
        let mut open: Vec<Session> = (0..MOST as u64).map(|id| terminals.reserve(id).unwrap()).collect();
        assert!(terminals.reserve(99).is_none());
        open.pop();
        assert!(terminals.reserve(0).is_none(), "an id is used once");
        assert!(terminals.reserve(99).is_some());
    }
}
