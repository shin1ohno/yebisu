//! Which questions belong to which session, and which report concerns which
//! question.
//!
//! One session can have several questions at once: read-only tools run in
//! parallel, and each of them asks (measured). A newer question therefore says
//! nothing about an older one, and `PostToolUse` counts only for the call it
//! names.

use crate::source::Episode;
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::{VecDeque, hash_map::DefaultHasher},
    hash::{Hash as _, Hasher as _},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};
use tokio::sync::mpsc;

/// Reports that can be waiting for one question; more would say the same.
const NEWS: usize = 8;
const MAX_NAME: usize = 256;
const MAX_CLAIMED: usize = 256;

/// The session, subagent and call that an event names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subject {
    pub session: String,
    /// Set inside a subagent.
    pub agent: Option<String>,
    /// The tool and its input, hashed. `PermissionRequest` carries no call
    /// identifier, so equal calls are told apart only by their order.
    pub call: Option<u64>,
}

impl Subject {
    pub fn from_payload(payload: &[u8]) -> Option<Self> {
        #[derive(Deserialize)]
        struct Fields {
            session_id: String,
            #[serde(default)]
            agent_id: Option<String>,
            #[serde(default)]
            tool_name: Option<String>,
            #[serde(default)]
            tool_input: Value,
        }
        let fields: Fields = serde_json::from_slice(payload).ok()?;
        let short = |text: &String| text.len() <= MAX_NAME;
        if !short(&fields.session_id) || !fields.agent_id.as_ref().is_none_or(short) {
            return None;
        }
        Some(Self {
            session: fields.session_id,
            agent: fields.agent_id,
            call: fields.tool_name.map(|tool| call(&tool, &fields.tool_input)),
        })
    }
}

/// The interactive tools come back with another input than they asked with: a
/// question gets its answers added, a plan loses its text (both measured).
fn call(tool: &str, input: &Value) -> u64 {
    let mut hasher = DefaultHasher::new();
    tool.hash(&mut hasher);
    match tool {
        "ExitPlanMode" => {}
        "AskUserQuestion" => input.get("questions").hash(&mut hasher),
        _ => input.hash(&mut hasher),
    }
    hasher.finish()
}

/// What a report means for one question. Before the answer it ends the
/// question; after it, it shows that the agent went on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum News {
    /// The call ran, or failed.
    Ran,
    /// The turn or the subagent ended.
    TurnOver,
    SessionOver,
    /// Something happened that proves nothing by itself.
    Look,
}

#[derive(Debug)]
struct Entry {
    episode: Episode,
    subject: Subject,
    /// A device answered it, and the agent has not been seen working since.
    answered: bool,
    /// `Ran` was reported to it, so an equal call's report is for another one.
    ran: bool,
    news: mpsc::Sender<News>,
}

/// Every question of this source that still matters, oldest first.
#[derive(Debug, Default)]
pub struct Book {
    entries: Mutex<Vec<Entry>>,
    /// Calls whose decision by a hook was already counted for one question.
    claimed: Mutex<VecDeque<String>>,
}

/// One question's place in the book; dropping it gives the place back.
#[derive(Debug)]
pub struct Page {
    book: Arc<Book>,
    episode: Episode,
    pub news: mpsc::Receiver<News>,
}

impl Book {
    fn entries(&self) -> MutexGuard<'_, Vec<Entry>> {
        // Every change is a single step, so a panic elsewhere leaves no half.
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn open(self: &Arc<Self>, episode: Episode, subject: Subject) -> Page {
        let (sender, news) = mpsc::channel(NEWS);
        self.entries().push(Entry {
            episode,
            subject,
            answered: false,
            ran: false,
            news: sender,
        });
        Page {
            book: self.clone(),
            episode,
            news,
        }
    }

    /// Counts the decision of one call for one question. Equal questions can
    /// be told apart only by each of them taking another decision.
    pub fn claim(&self, call: &str) -> bool {
        let mut claimed = self.claimed.lock().unwrap_or_else(PoisonError::into_inner);
        if claimed.iter().any(|known| known == call) {
            return false;
        }
        claimed.push_back(call.to_owned());
        if claimed.len() > MAX_CLAIMED {
            claimed.pop_front();
        }
        true
    }

    /// Passes an event of the agent on to the questions it concerns.
    pub fn report(&self, event: &str, subject: &Subject) {
        let mut entries = self.entries();
        let same_agent = |entry: &Entry| {
            entry.subject.session == subject.session && entry.subject.agent == subject.agent
        };
        let news = match event {
            "PostToolUse" | "PostToolUseFailure" => {
                let concerned = |entry: &Entry| {
                    !entry.ran && same_agent(entry) && entry.subject.call == subject.call
                };
                // Of two equal calls the answered one is the likelier to have
                // run. Taking the other would hide a question that is open.
                let index = entries
                    .iter()
                    .position(|entry| entry.answered && concerned(entry))
                    .or_else(|| entries.iter().position(concerned));
                if let Some(entry) = index.and_then(|index| entries.get_mut(index)) {
                    entry.ran = true;
                    let _ = entry.news.try_send(News::Ran);
                }
                return;
            }
            "Stop" | "StopFailure" | "SubagentStop" | "Interrupt" => News::TurnOver,
            "SessionEnd" => News::SessionOver,
            "UserPromptSubmit" => News::Look,
            _ => return,
        };
        let whole_session = news == News::SessionOver;
        for entry in entries.iter().filter(|entry| {
            same_agent(entry) || (whole_session && entry.subject.session == subject.session)
        }) {
            // The hints may not take the room of the news that ends a question.
            if news != News::Look || entry.news.capacity() > NEWS / 2 {
                let _ = entry.news.try_send(news);
            }
        }
    }
}

impl Page {
    pub fn episode(&self) -> Episode {
        self.episode
    }

    pub fn answered(&self) {
        let mut entries = self.book.entries();
        if let Some(entry) = entries
            .iter_mut()
            .find(|entry| entry.episode == self.episode)
        {
            entry.answered = true;
        }
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        self.book
            .entries()
            .retain(|entry| entry.episode != self.episode);
    }
}
