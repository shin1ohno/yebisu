//! Which questions belong to which session, and which report concerns which
//! question.
//!
//! One session can have several questions at once: read-only tools run in
//! parallel, and each of them asks (measured). A newer question therefore says
//! nothing about an older one, and `PostToolUse` counts only for the call it
//! names.
//!
//! Reports come from processes of their own, in whatever order the system lets
//! them run. The report of a finished call can arrive when the next question,
//! about an equal call, is already open. A question therefore stays in here
//! until its turn is over, so that its late report finds it.

use super::transcript::Call;
use crate::{hook::wire, source::Episode};
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash as _, Hasher as _},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};
use tokio::sync::mpsc;

/// Reports that can be waiting for one question; more would say the same.
const NEWS: usize = 8;
const MAX_NAME: usize = 256;
/// Questions kept after their end, for all sessions together.
const MAX_OVER: usize = 256;

/// Ranks of an entry whose first look did not find the call in question: it
/// found none at all, or only others.
const NOTHING_KNOWN: usize = usize::MAX - 1;
const ONLY_OTHERS: usize = usize::MAX;

/// The session, subagent and call that an event names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subject {
    pub session: String,
    /// Set inside a subagent.
    pub agent: Option<String>,
    /// The person's message that the agent works on.
    pub prompt: Option<String>,
    /// The tool and its input, hashed.
    pub call: Option<u64>,
    /// The call itself. `PermissionRequest` does not name it; the transcript
    /// tells which calls it can be.
    pub id: Option<String>,
}

impl Subject {
    pub fn from_payload(payload: &[u8]) -> Option<Self> {
        #[derive(Deserialize)]
        struct Fields {
            session_id: String,
            #[serde(default)]
            agent_id: Option<String>,
            #[serde(default)]
            prompt_id: Option<String>,
            #[serde(default)]
            tool_use_id: Option<String>,
            #[serde(default)]
            tool_name: Option<String>,
            #[serde(default)]
            tool_input: Value,
        }
        let fields: Fields = wire::parse(payload)?;
        let names = [&fields.agent_id, &fields.prompt_id, &fields.tool_use_id];
        let short = |text: &String| text.len() <= MAX_NAME;
        if !names.into_iter().flatten().all(short) || !short(&fields.session_id) {
            return None;
        }
        Some(Self {
            session: fields.session_id,
            agent: fields.agent_id,
            prompt: fields.prompt_id,
            call: fields.tool_name.map(|tool| call(&tool, &fields.tool_input)),
            id: fields.tool_use_id,
        })
    }

    /// Whether a question about it is the last message of a turn. Every other
    /// question is about a call.
    fn is_turn_end(&self) -> bool {
        self.call.is_none()
    }

    fn same_agent(&self, other: &Self) -> bool {
        self.session == other.session && self.agent == other.agent
    }

    /// Whether both can belong to one turn. A subagent can outlive the turn
    /// that started it, and its events then name another one (measured).
    fn same_turn(&self, other: &Self) -> bool {
        match (&self.prompt, &other.prompt) {
            (Some(one), Some(other)) if self.agent.is_none() => one == other,
            _ => true,
        }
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
    /// The calls in the transcript that can be the question's; empty while
    /// that is not known.
    calls: Vec<String>,
    /// The calls that the first look found in the transcript and that could be
    /// the question's. It was too early to be sure: the agent may write its call
    /// down a moment after it has asked. So they only say which of several equal
    /// questions a report is likelier to be about.
    hints: Vec<String>,
    /// A device's answer was handed over.
    answered: bool,
    /// `Ran` was reported to it, or its call does not run at all: an equal
    /// call's report is for another question.
    ran: bool,
    /// Only kept for a report that is still on its way.
    over: bool,
    /// Its turn has ended as well, so nothing more is on its way.
    turn_over: bool,
    news: mpsc::Sender<News>,
}

impl Entry {
    /// Whether the report of a finished call can be about the question's.
    fn can_have_run(&self, report: &Subject) -> bool {
        let fits = match &report.id {
            Some(id) if !self.calls.is_empty() => self.calls.contains(id),
            // Without the transcript only the content is left to compare.
            _ => self.subject.call == report.call && self.subject.same_turn(report),
        };
        fits && !self.ran && self.subject.same_agent(report)
    }

    /// The call, once only one is left that it can be.
    fn known(&self) -> Option<&String> {
        match self.calls.as_slice() {
            [call] => Some(call),
            _ => None,
        }
    }

    /// Among several that a report fits, the lowest comes first, and of those
    /// the oldest. Taking a wrong one would hide a question that is open, or
    /// keep one that was answered at the terminal.
    fn rank(&self, report: &Subject) -> (usize, u8) {
        let named = match &report.id {
            id @ Some(_) if self.known() == id.as_ref() => 0,
            // Equal calls appear one after another, so the fewer there were at
            // the first look, the more it says that this one was among them.
            Some(id) if self.hints.contains(id) => self.hints.len(),
            Some(_) if !self.hints.is_empty() => ONLY_OTHERS,
            _ => NOTHING_KNOWN,
        };
        let state = match (self.over, self.answered) {
            (true, _) => 0,
            (false, true) => 1,
            (false, false) => 2,
        };
        (named, state)
    }
}

/// Every question of this source that still matters, oldest first.
#[derive(Debug, Default)]
pub struct Book {
    entries: Mutex<Vec<Entry>>,
}

/// One question's place in the book.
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
        let turn_over = subject.is_turn_end();
        let mut entries = self.entries();
        if !turn_over {
            // The agent goes on, whoever had it do that.
            for entry in entries.iter().filter(|entry| entry.subject.is_turn_end()) {
                if entry.subject.same_agent(&subject) {
                    let _ = entry.news.try_send(News::TurnOver);
                }
            }
        }
        entries.push(Entry {
            episode,
            subject,
            calls: Vec::new(),
            hints: Vec::new(),
            answered: false,
            ran: false,
            over: false,
            turn_over,
            news: sender,
        });
        drop(entries);
        Page {
            book: self.clone(),
            episode,
            news,
        }
    }

    /// Passes an event of the agent on to the questions it concerns.
    pub fn report(&self, event: &str, subject: &Subject) {
        let mut entries = self.entries();
        let news = match event {
            "PostToolUse" | "PostToolUseFailure" => {
                let entry = entries
                    .iter_mut()
                    .filter(|entry| entry.can_have_run(subject))
                    .min_by_key(|entry| entry.rank(subject));
                if let Some(entry) = entry {
                    entry.ran = true;
                    if let Some(id) = &subject.id {
                        entry.calls = vec![id.clone()];
                    }
                    let _ = entry.news.try_send(News::Ran);
                }
                return;
            }
            // `StopFailure` and `Interrupt` come only from entries that the
            // owner has added; the installer says why it leaves the latter out.
            "Stop" | "StopFailure" | "SubagentStop" | "Interrupt" => News::TurnOver,
            "SessionEnd" => News::SessionOver,
            "UserPromptSubmit" => News::Look,
            _ => return,
        };
        entries.retain_mut(|entry| {
            let concerned = match news {
                News::SessionOver => entry.subject.session == subject.session,
                _ => entry.subject.same_agent(subject),
            };
            if !concerned {
                return true;
            }
            let news = match news {
                // A new message of the person, unless it is the late report of
                // the one that began this very turn; and the end of any turn,
                // because this one has ended already.
                News::Look | News::TurnOver if entry.subject.is_turn_end() => {
                    let itself = news == News::Look && entry.subject.same_turn(subject);
                    if itself { News::Look } else { News::TurnOver }
                }
                // The late end of an earlier turn says nothing about this one.
                News::TurnOver if !entry.subject.same_turn(subject) => News::Look,
                news => news,
            };
            // The hints may not take the room of the news that ends a question.
            if news != News::Look || entry.news.capacity() > NEWS / 2 {
                let _ = entry.news.try_send(news);
            }
            entry.turn_over |= news != News::Look;
            !(entry.over && entry.turn_over)
        });
    }
}

impl Page {
    pub fn episode(&self) -> Episode {
        self.episode
    }

    fn change<T>(&self, change: impl FnOnce(&mut Entry) -> T) -> Option<T> {
        self.book
            .entries()
            .iter_mut()
            .find(|entry| entry.episode == self.episode)
            .map(change)
    }

    /// An answer is on its way to the agent.
    pub fn answered(&self) {
        self.change(|entry| entry.answered = true);
    }

    /// The agent took a refusal, so no report of this call will come.
    pub fn refused(&self) {
        self.change(|entry| entry.ran = true);
    }

    /// Which calls the transcript leaves for this question; one of them is its
    /// own. Once only one is left, it stays that one.
    /// Before the transcript is `sure` to have it, they are hints.
    pub fn can_be(&self, calls: &[Call], sure: bool) {
        self.change(|entry| {
            if entry.known().is_none() && !calls.is_empty() {
                let calls = calls.iter().map(|call| call.id.clone()).collect();
                if sure {
                    entry.calls = calls;
                } else if entry.hints.is_empty() {
                    entry.hints = calls;
                }
            }
        });
    }

    /// Whether this question is the one that is over now that `settled`, some of
    /// the calls that can be its own, were let run or refused. Its hook hears
    /// nothing of that, so of equal calls that wait side by side only the order
    /// tells whose they are, as with a report. Good enough to take a card away,
    /// whose twin stays; it proves nothing about an answer.
    pub fn takes<'a>(&self, settled: impl Iterator<Item = &'a Call>) -> bool {
        let mut entries = self.book.entries();
        let me = |entry: &Entry| entry.episode == self.episode;
        let Some(subject) = entries.iter().find(|entry| me(entry)) else {
            return false;
        };
        let mut about = subject.subject.clone();
        let mut taken: Vec<Episode> = Vec::new();
        for call in settled {
            about.id = Some(call.id.clone());
            let entry = entries
                .iter_mut()
                .filter(|entry| entry.can_have_run(&about) && !taken.contains(&entry.episode))
                .min_by_key(|entry| entry.rank(&about))
                .filter(|entry| entry.rank(&about).0 < NOTHING_KNOWN);
            match entry {
                Some(entry) if me(entry) => {
                    entry.calls = vec![call.id.clone()];
                    return true;
                }
                Some(entry) => taken.push(entry.episode),
                None => {}
            }
        }
        false
    }

    /// The calls that are known to belong to other questions.
    pub fn others(&self) -> Vec<String> {
        self.book
            .entries()
            .iter()
            .filter(|entry| entry.episode != self.episode)
            .filter_map(|entry| entry.known().cloned())
            .collect()
    }

    /// Counts what was decided about one call for this question; `false` when
    /// it counts for another one already. Equal questions can be told apart
    /// only by each of them taking another call.
    pub fn claim(&self, call: &str) -> bool {
        let mut entries = self.book.entries();
        let taken = entries.iter().any(|entry| {
            entry.episode != self.episode && entry.known().is_some_and(|known| known == call)
        });
        if taken {
            return false;
        }
        for entry in entries.iter_mut() {
            if entry.episode == self.episode {
                entry.calls = vec![call.to_owned()];
            }
        }
        true
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        let mut entries = self.book.entries();
        entries.retain_mut(|entry| {
            entry.over |= entry.episode == self.episode;
            !(entry.over && entry.turn_over)
        });
        let over = |entry: &Entry| entry.over;
        if entries.iter().filter(|entry| over(entry)).count() > MAX_OVER
            && let Some(oldest) = entries.iter().position(over)
        {
            entries.remove(oldest);
        }
    }
}
