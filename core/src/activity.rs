//! What the agents did, for the window: the last calls, redacted, in memory.

use crate::pool::lock;
use crate::redact::one_line;
use serde::Serialize;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tokio::sync::Notify;

const KEPT: usize = 200;

/// Unix milliseconds.
pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |now| now.as_millis() as u64)
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub id: u64,
    pub at: u64,
    pub client: String,
    pub alias: String,
    pub tool: String,
    pub text: String,
    /// `waiting`, `running`, `ok`, or the error code it ended with.
    pub state: String,
    pub detail: String,
    pub duration_ms: Option<u64>,
    #[serde(skip)]
    started: Instant,
}

pub struct Activity {
    events: Mutex<VecDeque<Event>>,
    changed: Arc<Notify>,
}

impl Activity {
    pub fn new(changed: Arc<Notify>) -> Self {
        Activity { events: Default::default(), changed }
    }

    pub fn start(&self, client: &str, alias: &str, tool: &str, text: &str) -> u64 {
        let mut events = lock(&self.events);
        let id = events.back().map_or(1, |last| last.id + 1);
        events.push_back(Event {
            id,
            at: now(),
            client: client.into(),
            alias: alias.into(),
            tool: tool.into(),
            text: one_line(text, 400),
            state: "waiting".into(),
            detail: String::new(),
            duration_ms: None,
            started: Instant::now(),
        });
        if events.len() > KEPT {
            events.pop_front();
        }
        drop(events);
        self.changed.notify_one();
        id
    }

    fn edit(&self, id: u64, edit: impl FnOnce(&mut Event)) {
        if let Some(event) = lock(&self.events).iter_mut().find(|event| event.id == id) {
            edit(event);
        }
        self.changed.notify_one();
    }

    /// The call was allowed; its duration counts from here.
    pub fn running(&self, id: u64) {
        self.edit(id, |event| {
            event.state = "running".into();
            event.started = Instant::now();
        });
    }

    pub fn end(&self, id: u64, state: &str, detail: &str) {
        self.edit(id, |event| {
            event.duration_ms = (event.state == "running").then(|| event.started.elapsed().as_millis() as u64);
            event.state = state.into();
            event.detail = one_line(detail, 300);
        });
    }

    pub fn clear(&self) {
        lock(&self.events).retain(|event| matches!(event.state.as_str(), "waiting" | "running"));
        self.changed.notify_one();
    }

    /// Newest first.
    pub fn list(&self) -> Vec<Event> {
        lock(&self.events).iter().rev().cloned().collect()
    }
}
