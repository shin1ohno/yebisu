//! What the connected hosts say, as the model's lists.
//!
//! A list is one daemon: a Herdr 1 host, or one session of a Herdr 2 host.
//! Each session has its own core with its own id, so the model knows it as
//! `host\0session`; a saved host's name holds no NUL.
use super::InboxState;
use crate::{
    app::Smoke,
    board::snapshot,
    shell::{
        HerdrKind,
        herdr2_frame::{
            CoreStatus, HERDR2_SESSION, session::split_pane_identity, sidebar::herdr2_hosts,
        },
        same_host::Folds,
        sidebar::{
            AgentIdentity,
            model::{AgentLine, HostLink, blocked_reason, host_link, snapshot_content},
            pins::CorePins,
        },
        sidebar_status::SidebarStatus,
    },
    terminal_view::TerminalView,
};
use gpui::Context;
use std::collections::{BTreeMap, BTreeSet};
use yebisu_parity::inbox::{AgentKey, Batch, Blocker, Effect, Herdr, Report, Word};

/// The saved host of a list.
pub(super) fn saved_host(list: &str) -> &str {
    list.split_once('\0').map_or(list, |(host, _)| host)
}

/// An agent of a Herdr 1 daemon.
pub(super) fn daemon_key(host: &str, pane: &str) -> AgentKey {
    AgentKey {
        host: host.to_owned(),
        herdr: Herdr::One,
        pane: pane.to_owned(),
    }
}

/// The agent at `address` in `session` of a Herdr 2 host.
pub(super) fn core_key(host: &str, session: &str, address: &str) -> AgentKey {
    let pane = if session == HERDR2_SESSION {
        address.to_owned()
    } else {
        format!("{session}\0{address}")
    };
    AgentKey {
        host: format!("{host}\0{session}"),
        herdr: Herdr::Two,
        pane,
    }
}

/// The model's name for a sidebar row's agent.
pub(super) fn key(id: &AgentIdentity) -> AgentKey {
    match id.kind {
        HerdrKind::Herdr1 => daemon_key(&id.host, &id.pane),
        HerdrKind::Herdr2 => {
            let (session, address) = split_pane_identity(&id.pane);
            core_key(&id.host, session, address)
        }
    }
}

/// The sidebar's name for one of the model's agents.
pub(super) fn identity(key: &AgentKey) -> AgentIdentity {
    AgentIdentity {
        host: saved_host(&key.host).to_owned(),
        kind: kind(key.herdr),
        pane: key.pane.clone(),
    }
}

fn word(status: SidebarStatus) -> Word {
    match status {
        SidebarStatus::NeedsYou => Word::Blocked,
        SidebarStatus::Error => Word::Error,
        SidebarStatus::Working => Word::Working,
        SidebarStatus::Done => Word::Done,
        SidebarStatus::Idle => Word::Idle,
        SidebarStatus::Unknown | SidebarStatus::NoStatus => Word::Unknown,
    }
}

/// herdr-core's `kind` of a blocked agent.
fn blocker(kind: &str) -> Blocker {
    match kind {
        "permission" => Blocker::Permission,
        "question" => Blocker::Question,
        "auth" => Blocker::Auth,
        _ => Blocker::Other,
    }
}

/// Adds what the core said about the agent beside its status word.
fn describe(report: &mut Report, status: Option<&CoreStatus>) {
    if let Some(status) = status.and_then(|entry| entry.status.as_ref()) {
        report.blocker = status.kind.as_deref().map(blocker);
        report.message = Some(status.msg.clone());
        report.progress = status.progress;
    }
}

fn kind(herdr: Herdr) -> HerdrKind {
    match herdr {
        Herdr::One => HerdrKind::Herdr1,
        Herdr::Two => HerdrKind::Herdr2,
    }
}

impl InboxState {
    /// Leaves one list of a machine that is connected under two addresses
    /// (herdr-app#1987), and moves what is known of its agents to the address
    /// that leads now, with the banners that open them.
    fn follow_routes(&mut self, folds: &Folds, batches: &mut Vec<Batch>) -> Vec<Effect> {
        batches.retain(|batch| folds.lists(saved_host(&batch.host), kind(batch.herdr)));
        let mut effects = Vec::new();
        for batch in &*batches {
            let lead = saved_host(&batch.host);
            for host in folds.routes(lead, kind(batch.herdr)) {
                let from = format!("{host}{}", &batch.host[lead.len()..]);
                let (to, epoch) = (&batch.host, &batch.epoch);
                effects.extend(self.model.hand_over(&from, to, batch.herdr, epoch));
                self.banners.hand_over(&from, to, batch.herdr, epoch);
            }
        }
        effects
    }
}

impl Smoke {
    /// `host` is about to be deleted. A machine that stays saved under another
    /// address keeps what was read there.
    pub(crate) fn hand_inbox_on(&mut self, host: &str, cx: &mut Context<Self>) {
        let folds = self.same_host_folds();
        let state = &mut self.shell.inbox;
        let marks = state.model.marks().iter();
        let marks = marks.map(|m| (m.key.host.clone(), m.key.herdr, m.epoch.clone()));
        let live = state.live.iter();
        let live = live.map(|((list, herdr), epoch)| (list.clone(), *herdr, epoch.clone()));
        let lists = marks.chain(live).collect::<BTreeSet<_>>();
        let mut effects = Vec::new();
        for (list, herdr, epoch) in lists.iter().filter(|(list, ..)| saved_host(list) == host) {
            if let Some(route) = folds.routes(host, kind(*herdr)).next() {
                let to = format!("{route}{}", &list[host.len()..]);
                effects.extend(state.model.hand_over(list, &to, *herdr, epoch));
                state.banners.hand_over(list, &to, *herdr, epoch);
                state.dirty.set(true);
            }
        }
        self.run_inbox_effects(effects, cx);
    }

    /// Reads every connected host's agents into the model. A list that is
    /// not here now has no rows until it is back.
    pub(super) fn read_hosts(&mut self, now_ms: u64, viewed: &BTreeSet<AgentKey>) -> Vec<Effect> {
        let mut batches = self.daemon_batches(now_ms);
        batches.extend(self.core_batches(now_ms));
        let folds = self.same_host_folds();
        let state = &mut self.shell.inbox;
        let handed = state.follow_routes(&folds, &mut batches);
        let live = batches
            .iter()
            .map(|batch| ((batch.host.clone(), batch.herdr), batch.epoch.clone()))
            .collect::<BTreeMap<_, _>>();
        for (list, herdr) in state.live.keys().filter(|key| !live.contains_key(*key)) {
            state.model.disconnect(list, *herdr);
        }
        state.known.extend(live.keys().cloned());
        state.live = live;
        let news = batches
            .into_iter()
            .flat_map(|batch| state.model.observe(batch, viewed));
        handed.into_iter().chain(news).collect()
    }

    /// Every connected Herdr 2 session's terminals, with their shared pins.
    fn core_pins(&self) -> BTreeMap<(String, String), CorePins> {
        let terminals = self.board.terminals(&self.terminal);
        terminals
            .filter(|t| t.core_mode && host_link(&t.live) == HostLink::Connected)
            .flat_map(|terminal| {
                sessions(terminal)
                    .into_iter()
                    .map(|(session, core_id, statuses)| {
                        let core = terminal.core.as_ref();
                        let shared = core.map(|core| core.shared_pins(&session));
                        let shared = shared.unwrap_or_default();
                        let pinned = |address: &String| shared.contains(address);
                        let terminals = statuses
                            .iter()
                            .map(|status| (status.address.clone(), pinned(&status.address)))
                            .collect();
                        let host = terminal.reconnect.target.clone();
                        ((host, session), CorePins { core_id, terminals })
                    })
            })
            .collect()
    }

    fn report(&self, key: AgentKey, line: &AgentLine) -> Report {
        Report {
            title: line.shown.clone(),
            place: line.place(&self.setup.host_name(&line.row.identity.host)),
            ..Report::new(key, word(line.row.status))
        }
    }

    fn daemon_batches(&self, now_ms: u64) -> Vec<Batch> {
        self.board
            .terminals(&self.terminal)
            .filter(|terminal| {
                !terminal.core_mode
                    && !terminal.reconnect.target.is_empty()
                    && host_link(&terminal.live) == HostLink::Connected
            })
            .filter_map(|terminal| Some((terminal, snapshot(&terminal.live)?)))
            .map(|(terminal, snap)| {
                let host = terminal.reconnect.target.clone();
                let (_, lines) = snapshot_content(&host, snap, &self.shell.sidebar);
                let reports = lines
                    .iter()
                    .map(|line| {
                        let pane = &line.row.identity.pane;
                        let mut report = self.report(daemon_key(&host, pane), line);
                        let agent = snap.agents.iter().find(|agent| agent.pane_id == *pane);
                        if let Some(agent) = agent {
                            report.seq = agent.state_change_seq;
                            report.message = (report.word == Word::Blocked)
                                .then(|| blocked_reason(agent))
                                .flatten();
                        }
                        report
                    })
                    .collect();
                Batch {
                    host,
                    herdr: Herdr::One,
                    epoch: snap.boot_id.clone(),
                    now_ms,
                    complete: true,
                    reports,
                }
            })
            .collect()
    }

    /// One list for each session that answered. The rows are the sidebar's,
    /// so an agent that two terminals or two hosts show is one agent here
    /// too; building them also records the receive order of AGENTS.
    fn core_batches(&self, now_ms: u64) -> Vec<Batch> {
        self.shell.sidebar.take_core_pins(self.core_pins());
        let hosts = herdr2_hosts(&self.shell.sidebar, &self.terminal, &self.board.hidden_core);
        let mut batches = Vec::new();
        for host in hosts.iter().filter(|h| h.link == HostLink::Connected) {
            let Some(terminal) = self.terminal_for(&host.host, HerdrKind::Herdr2) else {
                continue;
            };
            for (session, epoch, statuses) in sessions(terminal) {
                let reports = host
                    .agents
                    .iter()
                    .filter(|line| line.row.status.is_agent())
                    .filter_map(|line| {
                        let (of, address) = split_pane_identity(&line.row.identity.pane);
                        if of != session {
                            return None;
                        }
                        let mut report = self.report(core_key(&host.host, &session, address), line);
                        let status = statuses.iter().find(|entry| entry.address == address);
                        // The row of an agent that ended with its host is the
                        // sidebar's own (`resume_offer.rs`): nothing finished.
                        status?.status.as_ref()?;
                        describe(&mut report, status);
                        Some(report)
                    })
                    .collect();
                batches.push(Batch {
                    host: format!("{}\0{session}", host.host),
                    herdr: Herdr::Two,
                    epoch,
                    now_ms,
                    complete: true,
                    reports,
                });
            }
        }
        batches
    }
}

/// A connected host's sessions whose agents are known now: name, core id and
/// statuses. The shown one has none before its first list.
pub(super) fn sessions(terminal: &TerminalView) -> Vec<(String, String, Vec<CoreStatus>)> {
    let Some(core) = &terminal.core else {
        return Vec::new();
    };
    let own = core.statuses().map(|statuses| {
        (
            core.name().to_owned(),
            core.core_id().unwrap_or_default(),
            statuses,
        )
    });
    let others = core
        .sessions(terminal.live.input_epoch)
        .into_iter()
        .filter(|row| row.confirmed && row.name != core.name())
        .map(|row| (row.name, row.core_id.unwrap_or_default(), row.statuses));
    own.into_iter().chain(others).collect()
}
