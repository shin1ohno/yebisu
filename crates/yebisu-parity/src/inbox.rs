//! The Inbox: every agent of every host in the official app's groups, what
//! nobody has read yet, and what a row swipe does.
//!
//! Seen and unread follow herdr-app's docs/labels.md. Where a host sends no
//! `herdr.seen` label or no turn, this iPad's own marks decide (`marks`).
//! The caller gives the times and does what an [`Effect`] asks.

mod agent;
mod esc;
mod marks;
mod seen;
mod store;
mod swipe;
mod text;

pub use esc::{ESC_PENDING, EscGuard, EscRequest, EscTurn};
pub use marks::{MAX_MARKS_FILE, ReadMark, ReadMarks};
pub use store::{Inbox, MAX_AGENTS, MAX_HOSTS, MAX_REPORTS};
pub use swipe::{Action, Side, action};
pub use text::MAX_TEXT;

/// The terminal label with the last turn a person looked at.
pub const SEEN_LABEL: &str = "herdr.seen";
/// The terminal label of a pinned agent.
pub const PINNED_LABEL: &str = "herdr.pinned";
/// Longest host or pane name, in bytes, that can name an agent.
const MAX_NAME: usize = 1024;
/// Longest daemon epoch, in bytes; a longer one counts as unknown.
const MAX_EPOCH: usize = 256;

/// The turn in a [`SEEN_LABEL`] value; anything else is a missing label.
pub fn seen_turn(label: Option<&str>) -> Option<u64> {
    label?.parse().ok()
}

/// Whether a [`PINNED_LABEL`] value pins: it is there and not empty.
pub fn is_pinned(label: Option<&str>) -> bool {
    label.is_some_and(|value| !value.is_empty())
}

/// Which Herdr an agent belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Herdr {
    /// The daemon that keeps Done itself and sends a change number.
    One,
    /// The core that sends turns and labels.
    Two,
}

/// One agent: its host, its Herdr and its pane id or address there.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AgentKey {
    /// The saved host.
    pub host: String,
    /// Which Herdr of that host.
    pub herdr: Herdr,
    /// The same string as the sidebar's pane identity.
    pub pane: String,
}

/// The status word a host sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Word {
    /// It waits for an answer.
    Blocked,
    /// It failed.
    Error,
    /// It works.
    Working,
    /// It finished; only Herdr 1 also means "and nobody looked" by it.
    Done,
    /// It does nothing.
    Idle,
    /// Any word this build does not know.
    Unknown,
}

impl Word {
    /// It waits for a person.
    fn needs_you(self) -> bool {
        matches!(self, Self::Blocked | Self::Error)
    }

    /// It neither works nor waits, so it can be unread.
    fn calm(self) -> bool {
        matches!(self, Self::Done | Self::Idle | Self::Unknown)
    }
}

/// What a blocked agent waits for (Herdr 2's `kind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Blocker {
    /// Leave to do something.
    Permission,
    /// An answer.
    Question,
    /// A sign-in.
    Auth,
    /// Something this build does not know.
    Other,
}

impl Blocker {
    /// The row's text when the agent sent no message of its own.
    pub fn label(self) -> Option<&'static str> {
        match self {
            Self::Permission => Some("Asks for permission"),
            Self::Question => Some("Asks a question"),
            Self::Auth => Some("Asks you to sign in"),
            Self::Other => None,
        }
    }
}

/// What a host says about one agent. Its texts are untrusted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    /// The agent.
    pub key: AgentKey,
    /// Its status word.
    pub word: Word,
    /// Herdr 1's `state_change_seq`; 0 on Herdr 2.
    pub seq: u64,
    /// Herdr 2's `turn`, when this list has it.
    pub turn: Option<u64>,
    /// The `herdr.seen` label ([`seen_turn`]); a missing one is not 0.
    pub seen_turn: Option<u64>,
    /// What the row is called.
    pub title: String,
    /// Where it runs: space, tab or machine.
    pub place: String,
    /// What it waits for.
    pub blocker: Option<Blocker>,
    /// What it says about its state.
    pub message: Option<String>,
    /// Its progress in percent.
    pub progress: Option<u8>,
}

impl Report {
    /// A report with nothing but a status word.
    pub fn new(key: AgentKey, word: Word) -> Self {
        Self {
            key,
            word,
            seq: 0,
            turn: None,
            seen_turn: None,
            title: String::new(),
            place: String::new(),
            blocker: None,
            message: None,
            progress: None,
        }
    }
}

/// One list of a host's agents, after viewers and duplicates are removed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Batch {
    /// The saved host.
    pub host: String,
    /// Which Herdr of that host.
    pub herdr: Herdr,
    /// Its boot id (Herdr 1) or core id (Herdr 2); empty: unknown.
    // It must stay the same over a reconnect: a new one clears the read marks.
    pub epoch: String,
    /// When the list arrived.
    pub now_ms: u64,
    /// False while a part of the host is not listed yet.
    // Then a missing agent is not gone. Until the first complete list, a new
    // one is not news.
    pub complete: bool,
    /// The agents.
    pub reports: Vec<Report>,
}

/// The Inbox groups; the declaration order is the display order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Group {
    /// Blocked or failed.
    NeedsYou,
    /// Finished and unread.
    Done,
    /// Working.
    Working,
    /// Everything else.
    Idle,
}

impl Group {
    /// The group's heading.
    pub fn label(self) -> &'static str {
        match self {
            Self::NeedsYou => "Needs you",
            Self::Done => "Done",
            Self::Working => "Working",
            Self::Idle => "Idle",
        }
    }
}

/// One drawn agent. Its texts are one line, bounded and without controls.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// The agent.
    pub key: AgentKey,
    /// The daemon epoch it was drawn from; an action on another is stale.
    pub epoch: String,
    /// Its group.
    pub group: Group,
    /// Whether it has the unread dot: exactly the rows in Done.
    pub unread: bool,
    /// Whether it is pinned.
    pub pinned: bool,
    /// Its title; empty when the host sent none.
    pub title: String,
    /// Where it runs.
    pub place: String,
    /// Its message, or what it waits for.
    pub detail: Option<String>,
    /// Percent, only while it works.
    pub progress: Option<u8>,
    /// When its state last changed; 0 when that was before the first list.
    pub since_ms: u64,
}

/// A change that deserves a banner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum News {
    /// It waits for a person or failed.
    NeedsYou,
    /// It finished and nobody saw it.
    Done,
}

/// One banner inside the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Banner {
    /// The agent to open.
    pub key: AgentKey,
    /// What happened.
    pub news: News,
    /// The turn it belongs to, on hosts with turns.
    pub turn: Option<u64>,
    /// As in its row.
    pub title: String,
    /// As in its row.
    pub place: String,
    /// As in its row.
    pub detail: Option<String>,
}

/// What the caller must do after a change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Show this banner.
    Banner(Banner),
    /// Write `herdr.seen=<turn>` on the agent's terminal.
    WriteSeen {
        /// The agent.
        key: AgentKey,
        /// The value.
        turn: u64,
    },
    /// Write [`Inbox::marks`] to its file; at most one, always last.
    Save,
}
