//! What finds waiting agents. A source knows one kind of agent interface. It
//! reports to the origin with [`SourceEvent`], in order, and it alone hands an
//! accepted answer to the agent.

pub mod claude;
pub mod claude_adapter;
pub mod codex;
pub mod herdr;

use crate::origin::Roster;
use std::path::PathBuf;
use tokio::sync::oneshot;
use yebisu_bell_core::{
    ask::Ask,
    desk::{Closed, Commit, HandOver},
    fleet::AgentState,
    id::DeviceId,
    record::Proof,
    trust::DeviceKeys,
};

/// A source's own name for one waiting episode; never shown and never reused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Episode(pub u64);

/// Which source reports, so a gap in one does not expire another's questions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SourceName {
    /// Waiting `yebisu-bell hook claude` processes.
    ClaudeHook,
    /// The Codex app server.
    Codex,
    /// Agent states and screens of the local Herdr servers.
    Herdr,
    /// `yebisu-bell ask-test`. The report leaves its questions out.
    AskTest,
}

/// An accepted answer for the source that asked. The source drops `done`
/// unanswered only when it cannot know the end, which counts as unknown.
#[derive(Debug)]
pub struct HandOff {
    pub commit: Commit,
    /// Looked at once more right before the agent gets the answer. When it is
    /// gone, the agent gets nothing and the end is unknown.
    pub right: Right,
    pub done: oneshot::Sender<HandOver>,
}

/// The right of the device whose answer was accepted. An answer waits for the
/// disk and for looks at the agent, and the owner may remove the device
/// meanwhile. They are then told that nothing of it counts any more, so that
/// must be true of an answer that was accepted before, too.
#[derive(Debug)]
pub struct Right {
    roster: Roster,
    device: DeviceId,
    keys: Box<DeviceKeys>,
}

impl Right {
    /// The right that `device` has now, if it has one.
    pub fn of(roster: &Roster, device: DeviceId) -> Option<Self> {
        let keys = roster.borrow().get(&device).cloned()?;
        Some(Self {
            roster: roster.clone(),
            device,
            keys: Box::new(keys),
        })
    }

    pub fn keys(&self) -> &DeviceKeys {
        &self.keys
    }

    /// Whether the device still has it, with the same keys.
    pub fn holds(&self) -> bool {
        self.roster.borrow().get(&self.device) == Some(&*self.keys)
    }
}

/// How a device may answer an episode.
#[derive(Debug)]
pub enum Channel {
    /// Takes one answer. The receiver being gone means the agent went on.
    Once(oneshot::Sender<HandOff>),
    /// Shown on the devices, answered only at a terminal.
    TerminalOnly,
}

/// One agent as a source sees it. `key` joins what several sources say about
/// the same terminal; it is a Herdr pane or terminal when there is one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observed {
    pub key: AgentKey,
    pub name: String,
    pub place: String,
    pub state: AgentState,
    pub terminal: bool,
}

/// Names one agent's terminal on this host.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AgentKey {
    /// A Herdr 1 pane: session, daemon boot, pane.
    Herdr {
        session: String,
        boot: String,
        pane: String,
    },
    /// A Herdr 2 terminal: session, core, server process, address.
    Core {
        session: String,
        core: String,
        server: String,
        address: String,
    },
    /// An agent outside Herdr, by its own session identifier.
    Session(String),
}

#[derive(Debug)]
pub enum SourceEvent {
    /// An agent started waiting.
    Asked {
        source: SourceName,
        episode: Episode,
        agent: Option<AgentKey>,
        ask: Box<Ask>,
        channel: Channel,
        /// When the source first saw it, on the monotonic clock.
        seen_mono_ms: u64,
        lifetime_ms: u64,
        /// Somebody has just used the agent's terminal and probably sees it.
        attended: bool,
        /// An earlier episode of this source about the very same request, which
        /// was withdrawn although the agent went on waiting. Who was alerted for
        /// that one hears no second alarm.
        repeats: Option<Episode>,
    },
    /// The episode ended without a device.
    Ended {
        source: SourceName,
        episode: Episode,
        how: Closed,
    },
    /// An agent whose question was answered was seen working again.
    Resumed {
        source: SourceName,
        episode: Episode,
        /// When it was seen, on the monotonic clock; the event may come later.
        seen_mono_ms: u64,
    },
    /// The agent has said who allowed the call of an episode whose hand-over
    /// ended as [`HandOver::Started`].
    Proved {
        source: SourceName,
        episode: Episode,
        result: Proof,
    },
    /// The terminal of an open episode goes by another name now: its pane was
    /// moved, or its server was replaced while it went on.
    Moved {
        source: SourceName,
        episode: Episode,
        agent: AgentKey,
    },
    /// The complete list of this source's agents; replaces the last one.
    Agents {
        source: SourceName,
        agents: Vec<Observed>,
    },
    /// Changes may have been missed: every open question of this source ends.
    Gap { source: SourceName },
    /// A terminal server that this source had followed answers and cannot be
    /// understood any more. Its agents have already left the list. Only the
    /// record hears of this.
    Unreadable { source: SourceName },
    /// The absolute folder the agent of an open episode works in, sent after
    /// its `Asked`. Without it, working-tree changes need a known terminal.
    Folder {
        source: SourceName,
        episode: Episode,
        folder: PathBuf,
    },
}
