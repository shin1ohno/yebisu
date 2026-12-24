//! The agents that wait for the user, across hosts, in a steady order, with
//! what they ask. `view` draws them; this file holds no drawing.
use super::{
    HerdrKind,
    herdr2_frame::session::split_pane_identity,
    sidebar::{
        AgentIdentity,
        model::{AgentLine, HostEntry},
    },
    sidebar_status::SidebarStatus,
};
use crate::{
    app::Smoke,
    core::ask::{Ask, Sent},
};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

pub(crate) mod view;

/// One waiting agent as a card shows it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Waiting {
    pub(crate) line: AgentLine,
    pub(crate) boot: String,
    pub(crate) generation: u64,
    pub(crate) since: Duration,
    pub(crate) ask: Option<Ask>,
    /// The words of the status report, until the terminal was read.
    pub(crate) report: String,
    pub(crate) sent: Option<Sent>,
}

#[derive(Debug, Default)]
pub(crate) struct AttentionState {
    /// When each waiting agent was first drawn as waiting.
    first: BTreeMap<AgentIdentity, (u64, Instant)>,
    counter: u64,
    /// The cards drawn last, to notice when they moved.
    drawn: Vec<AgentIdentity>,
    moved: Option<Instant>,
    /// The user closed the inbox over the terminal; a new question opens it.
    dismissed: Option<u64>,
}

impl AttentionState {
    /// Keeps the arrival order: an agent that starts to wait goes last.
    fn arrive(&mut self, waiting: &[AgentIdentity], now: Instant) {
        self.first.retain(|id, _| waiting.contains(id));
        for id in waiting {
            if !self.first.contains_key(id) {
                self.counter += 1;
                self.first.insert(id.clone(), (self.counter, now));
            }
        }
    }

    /// Notes what this frame draws; cards that leave shift the others.
    fn draws(&mut self, cards: Vec<AgentIdentity>, now: Instant) {
        if !cards.starts_with(&self.drawn) {
            self.moved = Some(now);
        }
        self.drawn = cards;
    }

    /// Whether a tap now may be meant for a card that has just moved away.
    fn guarded(&self, guard: Duration, now: Instant) -> bool {
        self.moved
            .is_some_and(|moved| now.saturating_duration_since(moved) < guard)
    }

    pub(crate) fn dismiss(&mut self) {
        self.dismissed = Some(self.counter);
    }

    pub(crate) fn reopen(&mut self) {
        self.dismissed = None;
    }

    pub(crate) fn is_dismissed(&self) -> bool {
        self.dismissed == Some(self.counter)
    }
}

impl Smoke {
    /// The waiting agents of every connected host, longest waiting first.
    pub(crate) fn waiting_agents(&mut self) -> Vec<Waiting> {
        let rows = self.sidebar_rows("");
        let hosts = rows.hosts;
        let lines: Vec<AgentLine> = rows
            .agents
            .into_iter()
            .filter(|line| line.row.status == SidebarStatus::NeedsYou)
            .collect();
        let now = Instant::now();
        let ids: Vec<_> = lines.iter().map(|l| l.row.identity.clone()).collect();
        self.shell.attention.arrive(&ids, now);
        let mut waiting: Vec<(u64, Waiting)> = lines
            .into_iter()
            .filter_map(|line| {
                let (rank, since) = *self.shell.attention.first.get(&line.row.identity)?;
                let waited = now.saturating_duration_since(since);
                Some((rank, self.waiting(line, &hosts, waited)?))
            })
            .collect();
        waiting.sort_by_key(|(rank, _)| *rank);
        waiting.into_iter().map(|(_, waiting)| waiting).collect()
    }

    fn waiting(&self, line: AgentLine, hosts: &[HostEntry], since: Duration) -> Option<Waiting> {
        let id = &line.row.identity;
        let host = hosts
            .iter()
            .find(|host| host.host == id.host && host.kind == id.kind)?;
        let (_, address) = split_pane_identity(&id.pane);
        let core = (id.kind == HerdrKind::Herdr2)
            .then(|| self.terminal_for(&id.host, id.kind)?.core.as_ref())
            .flatten();
        let report = core
            .and_then(crate::core::Session::statuses)
            .and_then(|all| all.into_iter().find(|s| s.address == address))
            .and_then(|status| status.status)
            .map(|status| sheprd_client::text::safe_text(&status.msg, 200))
            .unwrap_or_default();
        Some(Waiting {
            boot: host.boot.clone(),
            generation: host.generation,
            since,
            ask: core.and_then(|core| core.ask(address)),
            sent: core.and_then(|core| core.answered(address)),
            report,
            line,
        })
    }

    /// Answers a card: the key goes to that agent only, and only while its
    /// terminal still shows the question the card showed (`core/ask.rs`).
    pub(crate) fn answer_waiting(&mut self, to: &Waiting, key: &str) -> crate::Result<()> {
        let stale = || crate::Error::Ssh("The question changed; read it again".into());
        let guard = Duration::from_millis(super::design::current().guard_ms);
        if self.shell.attention.guarded(guard, Instant::now()) {
            return Ok(());
        }
        let id = &to.line.row.identity;
        let (_, address) = split_pane_identity(&id.pane);
        let view = self
            .terminal_for(&id.host, id.kind)
            .filter(|view| view.live.connected && view.link.generation == to.generation)
            .ok_or_else(stale)?;
        let core = view.core.as_ref().ok_or_else(stale)?;
        let ask = to.ask.clone().ok_or_else(stale)?;
        core.answer(address, ask, key)
    }

    /// The terminal shown belongs to this agent.
    pub(crate) fn shows_agent(&self, id: &AgentIdentity) -> bool {
        let (_, address) = split_pane_identity(&id.pane);
        self.terminal.reconnect.target == id.host
            && self.terminal.herdr_kind() == id.kind
            && crate::board::snapshot(&self.terminal.live)
                .is_some_and(|s| s.focused_pane_id.as_deref() == Some(address))
    }
}

#[cfg(test)]
#[path = "attention_tests.rs"]
mod tests;
