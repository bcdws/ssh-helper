//! The approval queue: what is waiting for the user, one entry per call.
//!
//! A call waits only as long as its client does. Its entry then stays in the
//! window, and the answer given later applies once to the identical call.

use crate::errors::{Code, Failure, Result};
use crate::pool::lock;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{Notify, oneshot};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

/// How long an answer waits for the call it was given for.
const ANSWER_VALID: Duration = Duration::from_secs(600);
/// How long an entry stays that no call waits for.
const LEFT_VALID: Duration = Duration::from_secs(1800);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// The vault is locked: unlocking it answers.
    Unlock,
    Operation,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Ask {
    pub kind: Kind,
    pub client: String,
    pub alias: String,
    pub tool: String,
    /// The whole operation, with invisible characters spelled out.
    pub text: String,
    /// Where or how it runs, when that is not plain.
    pub note: String,
    /// `text` holds characters that could disguise it.
    pub suspicious: bool,
    #[serde(skip)]
    pub caller: String,
    #[serde(skip)]
    pub host_id: String,
    /// Two calls with the same key are the same operation.
    #[serde(skip)]
    pub key: String,
}

enum State {
    Waiting(oneshot::Sender<bool>),
    /// The client was told to come back.
    Left(Instant),
    /// Answered after that, for the next identical call.
    Answered(bool, Instant),
}

struct Entry {
    id: u64,
    at: u64,
    ask: Ask,
    state: State,
}

#[derive(Default)]
struct Inner {
    last_id: u64,
    entries: Vec<Entry>,
    /// (caller, host id) → until when that session is not asked again.
    grants: HashMap<(String, String), Instant>,
}

impl Inner {
    fn prune(&mut self) {
        self.entries.retain(|entry| match entry.state {
            State::Waiting(_) => true,
            State::Left(at) => at.elapsed() < LEFT_VALID,
            State::Answered(_, at) => at.elapsed() < ANSWER_VALID,
        });
        self.grants.retain(|_, until| *until > Instant::now());
    }
}

#[derive(Clone, Serialize)]
pub struct Shown {
    pub id: u64,
    /// Unix milliseconds.
    pub at: u64,
    /// Whether the call is still there, or was told to come back.
    pub waiting: bool,
    #[serde(flatten)]
    pub ask: Ask,
}

pub struct Approvals {
    inner: Mutex<Inner>,
    changed: Arc<Notify>,
}

/// Takes the entry away when its call goes away.
struct Waiter<'a> {
    approvals: &'a Approvals,
    id: Option<u64>,
}

impl Drop for Waiter<'_> {
    fn drop(&mut self) {
        if let Some(id) = self.id {
            lock(&self.approvals.inner).entries.retain(|entry| entry.id != id);
            self.approvals.changed.notify_one();
        }
    }
}

fn verdict(approved: bool) -> Result<()> {
    if approved { Ok(()) } else { Err(Failure::new(Code::UserDenied, "the user did not allow this operation")) }
}

impl Approvals {
    pub fn new(changed: Arc<Notify>) -> Self {
        Approvals { inner: Default::default(), changed }
    }

    /// Wait for the user, at most for `wait`.
    pub async fn request(&self, ask: Ask, wait: Duration, cancel: &CancellationToken) -> Result<()> {
        let kind = ask.kind;
        let (sender, mut answer) = oneshot::channel();
        let id = {
            let mut inner = lock(&self.inner);
            inner.prune();
            if kind == Kind::Operation && inner.grants.contains_key(&(ask.caller.clone(), ask.host_id.clone())) {
                return Ok(());
            }
            let same = |entry: &Entry| entry.ask.key == ask.key && entry.ask.caller == ask.caller && entry.ask.kind == kind;
            if let Some(index) = inner.entries.iter().position(|entry| same(entry) && matches!(entry.state, State::Answered(..))) {
                let State::Answered(approved, _) = inner.entries.remove(index).state else { unreachable!("just matched") };
                return verdict(approved);
            }
            if let Some(entry) = inner.entries.iter_mut().find(|entry| same(entry) && matches!(entry.state, State::Left(_))) {
                entry.state = State::Waiting(sender);
                entry.id
            } else {
                inner.last_id += 1;
                let id = inner.last_id;
                inner.entries.push(Entry { id, at: crate::activity::now(), ask, state: State::Waiting(sender) });
                id
            }
        };
        self.changed.notify_one();
        let mut waiter = Waiter { approvals: self, id: Some(id) };
        tokio::select! {
            answered = &mut answer => {
                waiter.id = None;
                return verdict(answered.unwrap_or(false));
            }
            () = cancel.cancelled() => return Err(Failure::cancelled()),
            () = tokio::time::sleep(wait) => {}
        }
        waiter.id = None;
        if let Some(entry) = lock(&self.inner).entries.iter_mut().find(|entry| entry.id == id) {
            entry.state = State::Left(Instant::now());
        } else {
            // Answered in this very moment.
            return verdict(answer.try_recv().unwrap_or(false));
        }
        self.changed.notify_one();
        Err(Failure::new(
            Code::ApprovalPending,
            match kind {
                Kind::Unlock => "SSH Helper is locked and nobody unlocked it yet",
                Kind::Operation => "the user has not answered yet",
            },
        ))
    }

    /// Answer one entry; false when it is not there any more. `grant` also
    /// lets that session work on that host without asking for a while.
    pub fn answer(&self, id: u64, approved: bool, grant: Option<Duration>) -> bool {
        let mut inner = lock(&self.inner);
        let Some(entry) = inner.entries.iter().find(|entry| entry.id == id && !matches!(entry.state, State::Answered(..))) else { return false };
        let place = (entry.ask.caller.clone(), entry.ask.host_id.clone());
        let mut ids = vec![id];
        if approved && let Some(grant) = grant {
            ids.extend(
                inner
                    .entries
                    .iter()
                    .filter(|entry| entry.id != id && entry.ask.kind == Kind::Operation && entry.ask.caller == place.0 && entry.ask.host_id == place.1)
                    .map(|entry| entry.id),
            );
            inner.grants.insert(place, Instant::now() + grant);
        }
        for entry in std::mem::take(&mut inner.entries) {
            match entry.state {
                State::Waiting(sender) if ids.contains(&entry.id) => {
                    let _ = sender.send(approved);
                }
                State::Left(_) if ids.contains(&entry.id) => inner.entries.push(Entry { state: State::Answered(approved, Instant::now()), ..entry }),
                _ => inner.entries.push(entry),
            }
        }
        drop(inner);
        self.changed.notify_one();
        true
    }

    /// The vault is open: every call that waited for that goes on.
    pub fn unlocked(&self) {
        let mut inner = lock(&self.inner);
        for entry in std::mem::take(&mut inner.entries) {
            match entry.state {
                State::Waiting(sender) if entry.ask.kind == Kind::Unlock => {
                    let _ = sender.send(true);
                }
                _ if entry.ask.kind == Kind::Unlock => {}
                _ => inner.entries.push(entry),
            }
        }
    }

    /// Refuse everything that waits and forget every permission given.
    pub fn deny_all(&self) {
        let mut inner = lock(&self.inner);
        for entry in std::mem::take(&mut inner.entries) {
            if let State::Waiting(sender) = entry.state {
                let _ = sender.send(false);
            }
        }
        inner.grants.clear();
    }

    pub fn clear_grants(&self) {
        lock(&self.inner).grants.clear();
    }

    /// What was allowed on one host ends.
    pub fn revoke(&self, host_id: &str) {
        lock(&self.inner).grants.retain(|(_, host), _| host != host_id);
    }

    /// A client session ended: nothing of it comes back.
    pub fn forget(&self, caller: &str) {
        let mut inner = lock(&self.inner);
        inner.entries.retain(|entry| entry.ask.caller != caller);
        inner.grants.retain(|(held_by, _), _| held_by != caller);
        drop(inner);
        self.changed.notify_one();
    }

    /// What the window shows, oldest first.
    pub fn list(&self) -> Vec<Shown> {
        let mut inner = lock(&self.inner);
        inner.prune();
        inner
            .entries
            .iter()
            .filter(|entry| !matches!(entry.state, State::Answered(..)))
            .map(|entry| Shown { id: entry.id, at: entry.at, waiting: matches!(entry.state, State::Waiting(_)), ask: entry.ask.clone() })
            .collect()
    }
}

/// `text` with every character spelled out that could hide or reorder what the
/// user reads, and whether there was one.
pub fn spell_out(text: &str) -> (String, bool) {
    let mut shown = String::with_capacity(text.len());
    let mut suspicious = false;
    for c in text.chars() {
        let hidden = (c.is_control() && !matches!(c, '\n' | '\t'))
            || matches!(c, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}' | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{ffa0}'
                | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e0fff}');
        if hidden {
            suspicious = true;
            shown.push_str(&format!("⟨U+{:04X}⟩", u32::from(c)));
        } else {
            shown.push(c);
        }
    }
    (shown, suspicious)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(caller: &str, key: &str) -> Ask {
        Ask {
            kind: Kind::Operation,
            client: "test".into(),
            alias: "web".into(),
            tool: "ssh_run".into(),
            text: key.into(),
            note: String::new(),
            suspicious: false,
            caller: caller.into(),
            host_id: "h1".into(),
            key: key.into(),
        }
    }

    fn queue() -> Arc<Approvals> {
        Arc::new(Approvals::new(Default::default()))
    }

    fn start(queue: &Arc<Approvals>, ask: Ask, wait: u64, cancel: &CancellationToken) -> tokio::task::JoinHandle<Result<()>> {
        let (queue, cancel) = (queue.clone(), cancel.clone());
        tokio::spawn(async move { queue.request(ask, Duration::from_millis(wait), &cancel).await })
    }

    async fn settle() {
        tokio::time::sleep(Duration::from_millis(30)).await;
    }

    #[tokio::test]
    async fn every_call_needs_its_own_answer() {
        let (queue, cancel) = (queue(), CancellationToken::new());
        let first = start(&queue, ask("a", "ls"), 5000, &cancel);
        let second = start(&queue, ask("a", "ls"), 5000, &cancel);
        settle().await;
        let shown = queue.list();
        assert_eq!(shown.len(), 2);
        assert!(queue.answer(shown[0].id, true, None) && queue.answer(shown[1].id, false, None));
        let results = [first.await.unwrap(), second.await.unwrap()];
        assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
        assert_eq!(results.into_iter().find_map(Result::err).unwrap().code, Code::UserDenied);
        assert!(!queue.answer(shown[0].id, true, None), "an answer counts once");
        assert!(queue.list().is_empty());
    }

    #[tokio::test]
    async fn a_late_answer_applies_once_to_the_same_call() {
        let (queue, cancel) = (queue(), CancellationToken::new());
        assert_eq!(start(&queue, ask("a", "ls"), 10, &cancel).await.unwrap().unwrap_err().code, Code::ApprovalPending);
        let shown = queue.list();
        assert!(shown.len() == 1 && !shown[0].waiting);
        queue.answer(shown[0].id, true, None);
        assert!(queue.list().is_empty());
        // Neither another operation nor another client profits from it.
        for other in [ask("a", "ls -a"), ask("b", "ls")] {
            assert_eq!(start(&queue, other, 10, &cancel).await.unwrap().unwrap_err().code, Code::ApprovalPending);
        }
        assert!(start(&queue, ask("a", "ls"), 10, &cancel).await.unwrap().is_ok());
        assert!(start(&queue, ask("a", "ls"), 10, &cancel).await.unwrap().is_err());
        // Repeating an unanswered call takes its entry over instead of adding one.
        let before = queue.list().len();
        assert!(start(&queue, ask("a", "ls"), 10, &cancel).await.unwrap().is_err());
        assert_eq!(queue.list().len(), before);
    }

    #[tokio::test]
    async fn a_cancelled_or_dropped_call_leaves_nothing() {
        let (queue, cancel) = (queue(), CancellationToken::new());
        let call = start(&queue, ask("a", "ls"), 5000, &cancel);
        let dropped = start(&queue, ask("a", "pwd"), 5000, &CancellationToken::new());
        settle().await;
        cancel.cancel();
        dropped.abort();
        assert_eq!(call.await.unwrap().unwrap_err().code, Code::Cancelled);
        settle().await;
        assert!(queue.list().is_empty());
    }

    #[tokio::test]
    async fn a_grant_covers_one_session_on_one_host() {
        let (queue, cancel) = (queue(), CancellationToken::new());
        let calls = [start(&queue, ask("a", "ls"), 5000, &cancel), start(&queue, ask("a", "pwd"), 5000, &cancel)];
        settle().await;
        queue.answer(queue.list()[0].id, true, Some(Duration::from_secs(60)));
        for call in calls {
            assert!(call.await.unwrap().is_ok());
        }
        assert!(start(&queue, ask("a", "id"), 10, &cancel).await.unwrap().is_ok());
        assert!(start(&queue, ask("b", "id"), 10, &cancel).await.unwrap().is_err());
        assert!(start(&queue, Ask { host_id: "h2".into(), ..ask("a", "id") }, 10, &cancel).await.unwrap().is_err());
        queue.deny_all();
        assert!(start(&queue, ask("a", "id"), 10, &cancel).await.unwrap().is_err());
    }

    #[test]
    fn disguises_are_spelled_out() {
        assert_eq!(spell_out("ls\t中文\n"), ("ls\t中文\n".into(), false));
        assert_eq!(spell_out("a\u{202e}b\u{200b}\r\u{1b}"), ("a⟨U+202E⟩b⟨U+200B⟩⟨U+000D⟩⟨U+001B⟩".into(), true));
    }
}
