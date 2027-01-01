//! The threads of the app server that wait for somebody. Only those are joined
//! (`thread/resume`), and left again (`thread/unsubscribe`) once they go on: a
//! client that stays in a thread keeps the server from putting it away.

use super::{question::Home, wire::Id};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    path::PathBuf,
    time::Duration,
};
use tokio::time::Instant;

/// Threads followed at once; more of them wait at their terminals.
const MAX_THREADS: usize = 256;
/// Requests kept while the thread's folder is still being asked for.
const MAX_EARLY: usize = 16;
/// File changes kept per thread, each until it has ended. One request names one
/// of them.
const MAX_CHANGES: usize = 8;
/// Between two tries to join. A thread cannot be joined before its first turn
/// has begun, and a reply can be too large to be read.
const AGAIN: Duration = Duration::from_millis(250);
const LOST: Duration = Duration::from_secs(5);
/// How long the goal of a thread may take that this program has joined. Older
/// servers do not tell it.
const GOAL: Duration = Duration::from_secs(1);

/// A request as it came.
#[derive(Debug)]
pub(super) struct Raw {
    pub id: Id,
    pub method: String,
    pub params: Value,
}

#[derive(Debug, Default)]
enum Joined {
    #[default]
    No,
    Asked(Instant),
    Yes(Instant),
}

#[derive(Debug, Default)]
pub(super) struct Thread {
    pub home: Home,
    joined: Joined,
    waits: bool,
    /// Since when it does not.
    calm: Option<Instant>,
    next_try: Option<Instant>,
    early: Vec<Raw>,
    /// `changes` of the file changes that have begun, by item.
    changes: Vec<(String, Value)>,
    /// Whether its goal was told since this program asked to join, which it is
    /// once for that.
    told_goal: bool,
    /// When another client joined it, until somebody has looked for that one.
    opened: Option<Instant>,
}

#[derive(Debug, Default)]
pub(super) struct Threads(BTreeMap<String, Thread>);

/// Calls to make for a thread.
pub(super) type Call = (&'static str, Value);

impl Threads {
    pub(super) fn get(&self, thread: &str) -> Option<&Thread> {
        self.0.get(thread)
    }

    /// The thread's own word on whether it waits: `status` in a notice or in
    /// what `thread/read` returns. Returns whether it was given up instead.
    pub(super) fn status(&mut self, thread: &str, status: &Value) -> bool {
        let flags = status.get("activeFlags").and_then(Value::as_array);
        let waits = flags.is_some_and(|flags| {
            let known = |flag: &Value| {
                matches!(
                    flag.as_str(),
                    Some("waitingOnApproval" | "waitingOnUserInput")
                )
            };
            flags.iter().any(known)
        });
        if status.get("type").and_then(Value::as_str) == Some("notLoaded") {
            self.0.remove(thread);
            return true;
        }
        if waits && self.0.len() < MAX_THREADS {
            self.0.entry(thread.to_owned()).or_default();
        }
        if let Some(thread) = self.0.get_mut(thread) {
            if thread.waits && !waits {
                thread.calm = Some(Instant::now());
            }
            thread.waits = waits;
        }
        false
    }

    pub(super) fn remove(&mut self, thread: &str) {
        self.0.remove(thread);
    }

    /// Keeps a request that came before the folder of its thread is known, or
    /// gives it back to be looked at now.
    pub(super) fn hold(&mut self, thread: &str, raw: Raw) -> Option<Raw> {
        let Some(thread) = self.0.get_mut(thread) else {
            return Some(raw);
        };
        if !matches!(thread.joined, Joined::Asked(_)) {
            return Some(raw);
        }
        if thread.early.len() < MAX_EARLY {
            thread.early.push(raw);
        }
        None
    }

    /// The reply to `thread/resume`; `None` when it was refused. Returns the
    /// requests that waited for it.
    pub(super) fn joined(&mut self, thread: &str, reply: Option<&Value>) -> Vec<Raw> {
        let Some(thread) = self.0.get_mut(thread) else {
            return Vec::new();
        };
        let Some(reply) = reply else {
            thread.joined = Joined::No;
            thread.next_try = Some(Instant::now() + AGAIN);
            return std::mem::take(&mut thread.early);
        };
        thread.joined = Joined::Yes(Instant::now());
        let about = reply.get("thread").unwrap_or(&Value::Null);
        let path = |from: &Value, name: &str| {
            let path = PathBuf::from(from.get(name)?.as_str()?);
            path.is_absolute().then_some(path)
        };
        thread.home = Home {
            folder: path(reply, "cwd")
                .or_else(|| path(about, "cwd"))
                .unwrap_or_default(),
            file: path(about, "path"),
        };
        std::mem::take(&mut thread.early)
    }

    /// The thread's goal was told. Returns whether that means that another client
    /// has opened the thread.
    pub(super) fn goal(&mut self, thread: &str) -> bool {
        // This program joins only what is in here.
        let Some(thread) = self.0.get_mut(thread) else {
            return true;
        };
        if matches!(thread.joined, Joined::No) || !std::mem::replace(&mut thread.told_goal, true) {
            return false;
        }
        thread.opened = Some(Instant::now());
        true
    }

    /// The threads that another client joined before `look`, a look at the
    /// programs. A later look can miss that client, so this is told once.
    pub(super) fn opened(&mut self, look: Instant) -> HashSet<String> {
        let threads = self.0.iter_mut();
        let opened = threads.filter_map(|(name, thread)| {
            thread.opened.take_if(|at| *at <= look)?;
            Some(name.clone())
        });
        opened.collect()
    }

    /// The newest word on what a file change will do: the request for it does
    /// not repeat that.
    pub(super) fn changes(&mut self, thread: &str, item: &str, changes: Value) {
        let Some(thread) = self.0.get_mut(thread) else {
            return;
        };
        thread.changes.retain(|(known, _)| known != item);
        if thread.changes.len() >= MAX_CHANGES {
            thread.changes.remove(0);
        }
        thread.changes.push((item.to_owned(), changes));
    }

    /// The change is made or refused.
    pub(super) fn change_ended(&mut self, thread: &str, item: &str) {
        if let Some(thread) = self.0.get_mut(thread) {
            thread.changes.retain(|(known, _)| known != item);
        }
    }

    /// What is due: threads to join, and threads to leave that no question in
    /// `asking` belongs to.
    pub(super) fn due(&mut self, asking: &HashSet<&str>) -> Vec<(String, Call)> {
        let now = Instant::now();
        let mut calls = Vec::new();
        self.0.retain(|name, thread| {
            if let Joined::Asked(at) = thread.joined
                && now >= at + LOST
            {
                thread.joined = Joined::No;
            }
            let params = |more: Option<(&str, Value)>| {
                let mut params = json!({ "threadId": name });
                if let (Some(params), Some((name, value))) = (params.as_object_mut(), more) {
                    params.insert(name.to_owned(), value);
                }
                params
            };
            let needed = thread.waits || asking.contains(name.as_str());
            match thread.joined {
                Joined::No if thread.waits => {
                    if thread.next_try.is_none_or(|next| now >= next) {
                        thread.joined = Joined::Asked(now);
                        thread.told_goal = false;
                        // No other argument: they would change the thread.
                        let params = params(Some(("excludeTurns", true.into())));
                        calls.push((name.clone(), ("thread/resume", params)));
                    }
                    true
                }
                // Its goal is still to be told for that. Heard later, this would
                // pass for somebody else who has opened the thread.
                Joined::Yes(at) if !needed && (thread.told_goal || now >= at + GOAL) => {
                    calls.push((name.clone(), ("thread/unsubscribe", params(None))));
                    false
                }
                Joined::No => needed,
                Joined::Asked(_) | Joined::Yes(_) => true,
            }
        });
        calls
    }

    /// Whether there is anything to look after.
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether one is still to be joined.
    pub(super) fn are_joining(&self) -> bool {
        self.0
            .values()
            .any(|thread| !matches!(thread.joined, Joined::Yes(_)))
    }
}

impl Thread {
    pub(super) fn change(&self, item: &str) -> Option<&Value> {
        let mut known = self.changes.iter();
        known.find(|(known, _)| known == item).map(|(_, of)| of)
    }

    /// Whether it has not waited for anybody for at least `long`.
    pub(super) fn is_calm(&self, long: Duration) -> bool {
        !self.waits && self.calm.is_some_and(|since| since.elapsed() >= long)
    }
}

#[cfg(test)]
#[path = "threads_tests.rs"]
mod tests;
