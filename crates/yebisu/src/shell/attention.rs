//! The agents that wait for the user, across hosts, in a steady order, with
//! what they ask, and the way from a tap on a card to a checked answer.
//! `view` and `inbox` draw them; this file holds no drawing.
use super::{
    HerdrKind, design,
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
use gpui::Context;
use std::time::{Duration, Instant};

mod alert;
mod bar;
mod buttons;
pub(in crate::shell) mod facts;
mod fitting;
mod inbox;
mod label;
mod state;
mod together;
pub(in crate::shell) mod verbs;
pub(crate) mod view;

pub(crate) use bar::counted;
pub(crate) use state::AttentionState;
use state::Chosen;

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

impl Waiting {
    /// Whether this agent waits for words and not for a tap. In the facts form
    /// these are two kinds: only for the one the keyboard is of use.
    pub(super) fn wants_keys(&self) -> bool {
        let words = |ask: &Ask| ask.choices.is_empty() && !ask.hidden;
        design::current().question_form == design::QuestionForm::Facts
            && self.ask.as_ref().is_some_and(words)
    }
}

/// What a card does now.
#[derive(Clone, Debug, PartialEq)]
enum Phase {
    /// Its buttons answer.
    Open,
    /// Answered with this key; an Undo still takes it back.
    Held(String),
    /// Answered with this key.
    Answered(String),
}

/// A card to draw.
#[derive(Clone, Debug, PartialEq)]
struct CardOf {
    to: Waiting,
    phase: Phase,
    /// Why the last answer did not arrive.
    refused: Option<String>,
    /// All who ask the very same thing; empty for one alone. Then `to` is the
    /// first of them, and asks without its folder.
    with: Vec<together::Member>,
    /// Where they are, as their rows say it.
    places: together::Places,
}

impl Smoke {
    /// The waiting agents of every connected host, longest waiting first.
    pub(crate) fn waiting_agents(&mut self) -> Vec<Waiting> {
        let now = Instant::now();
        if self.shell.attention.is_touched(now) {
            return self.shell.attention.still.clone();
        }
        let rows = self.sidebar_rows("");
        let hosts = rows.hosts;
        let mut lines: Vec<AgentLine> = rows
            .agents
            .into_iter()
            .filter(|line| line.row.status == SidebarStatus::NeedsYou)
            .collect();
        // Of several that one status list reported, the first change first.
        lines.sort_by_key(|line| line.row.received);
        let ids: Vec<_> = lines.iter().map(|l| l.row.identity.clone()).collect();
        self.shell.attention.arrive(&ids, now);
        let mut waiting: Vec<(u64, Waiting)> = lines
            .into_iter()
            .filter_map(|line| {
                let (rank, since) = self.shell.attention.first(&line.row.identity)?;
                let waited = now.saturating_duration_since(since);
                Some((rank, self.waiting(line, &hosts, waited)?))
            })
            .collect();
        waiting.sort_by_key(|(rank, _)| *rank);
        let waiting: Vec<Waiting> = waiting.into_iter().map(|(_, waiting)| waiting).collect();
        self.shell.attention.still.clone_from(&waiting);
        waiting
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
        let report = match id.kind {
            HerdrKind::Herdr1 => self.herdr1_reason(id),
            HerdrKind::Herdr2 => core
                .and_then(crate::core::Session::statuses)
                .and_then(|all| all.into_iter().find(|s| s.address == address))
                .and_then(|status| status.status)
                .map(|status| status.msg),
        };
        let report = sheprd_client::text::safe_text(&report.unwrap_or_default(), 200);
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

    /// Why a Herdr 1 agent waits, in the words of its integration. Its
    /// terminal cannot be read from here, so its card only opens it.
    fn herdr1_reason(&self, id: &AgentIdentity) -> Option<String> {
        let live = &self.terminal_for(&id.host, id.kind)?.live;
        let agents = &crate::board::snapshot(live)?.agents;
        let agent = agents.iter().find(|agent| agent.pane_id == id.pane)?;
        let blocked = agent
            .state_labels
            .iter()
            .find(|(state, _)| state == "blocked");
        blocked.map(|(_, reason)| reason.clone())
    }

    /// How far the last answer to an agent got, also when it waits no more.
    fn sent_to(&self, id: &AgentIdentity) -> Option<Sent> {
        let (_, address) = split_pane_identity(&id.pane);
        let view = self.terminal_for(&id.host, id.kind)?;
        view.core.as_ref()?.answered(address)
    }

    /// The cards to draw, top to bottom: who waits, and answered cards that
    /// keep their place.
    fn attention_cards(&mut self) -> Vec<CardOf> {
        let design = design::current();
        let waiting = self.waiting_agents();
        let now = Instant::now();
        let sending = |id: &AgentIdentity| {
            let of = waiting.iter().find(|to| to.line.row.identity == *id);
            of.is_some_and(|to| to.sent == Some(Sent::Sending))
        };
        let asked = self.shell.attention.sharing.asked();
        let news = asked.filter_map(|id| Some((id.clone(), self.sent_to(id)?)));
        let news: Vec<(AgentIdentity, Sent)> = news.collect();
        let attention = &mut self.shell.attention;
        attention.sharing.hears(&news);
        // `waiting` is from before the finger came down, `news` is from now.
        let asks_again = |id: &AgentIdentity| {
            let asks = |to: &&Waiting| to.line.row.identity == *id && to.sent.is_none();
            let asks = waiting.iter().find(asks).is_some_and(|to| to.ask.is_some());
            asks && !news.iter().any(|(of, _)| of == id)
        };
        attention.prune(now, sending, asks_again);
        let mut cards: Vec<(u64, CardOf)> = waiting
            .into_iter()
            .filter_map(|to| {
                let id = &to.line.row.identity;
                let (rank, _) = attention.first(id)?;
                let chosen = attention.chosen(id);
                let held = chosen.is_some_and(|chosen| chosen.held.is_some());
                let failed = chosen.and_then(|chosen| chosen.failed.clone());
                let key = chosen.map(|chosen| chosen.key.clone()).unwrap_or_default();
                // The others of its card have no answer yet.
                let busy = chosen.is_some_and(|chosen| attention.sharing.is_busy(chosen.round));
                let (phase, refused) = match &to.sent {
                    _ if held => (Phase::Held(key), None),
                    _ if failed.is_some() => (Phase::Open, failed),
                    Some(Sent::Refused(why)) => (Phase::Open, Some(why.clone())),
                    // Drawn below while it lingers.
                    _ if chosen.is_some_and(|chosen| chosen.lingers > now) => return None,
                    Some(Sent::Delivered) if !busy || design.leave_at_once => return None,
                    Some(Sent::Sending) if design.leave_at_once => return None,
                    Some(Sent::Sending | Sent::Delivered) => (Phase::Answered(key), None),
                    None => (Phase::Open, None),
                };
                let card = CardOf {
                    to,
                    phase,
                    refused,
                    with: Vec::new(),
                    places: together::Places::default(),
                };
                Some((rank, card))
            })
            .collect();
        for (_, card) in &mut cards {
            if let Some(why) = card.refused.take() {
                card.refused = Some(attention.sharing.tells(card.id(), why));
            }
        }
        let drawn: Vec<AgentIdentity> = cards
            .iter()
            .map(|(_, card)| card.to.line.row.identity.clone())
            .collect();
        let lingering = attention
            .lingering(now)
            .filter(|chosen| !design.leave_at_once || chosen.lingers > now)
            .filter(|chosen| !drawn.contains(&chosen.to.line.row.identity));
        cards.extend(lingering.map(|chosen| {
            let card = CardOf {
                to: chosen.to.clone(),
                phase: Phase::Answered(chosen.key.clone()),
                refused: None,
                with: Vec::new(),
                places: together::Places::default(),
            };
            (chosen.rank, card)
        }));
        cards.sort_by_key(|(rank, _)| *rank);
        cards.into_iter().map(|(_, card)| card).collect()
    }

    /// Answers a card: the key goes to that agent only, and only while its
    /// terminal still shows the question the card showed (`core/ask.rs`).
    pub(crate) fn answer_waiting(&mut self, to: &Waiting, key: &str, cx: &mut Context<Self>) {
        if self.takes_tap(&to.line.row.identity) {
            self.take_answer((to, key), None, cx);
        }
    }

    /// Whether the card of `id` stood long enough to be meant, and was read.
    fn takes_tap(&mut self, id: &AgentIdentity) -> bool {
        let guard = Duration::from_millis(design::current().guard_ms);
        let attention = &mut self.shell.attention;
        attention.finger_up();
        attention.stands(id, guard, Instant::now()) && !attention.reads_on(id)
    }

    /// Types the answer, or holds it for an Undo; `round` tells a tap that
    /// answers others as well.
    fn take_answer(
        &mut self,
        (to, key): (&Waiting, &str),
        round: Option<u64>,
        cx: &mut Context<Self>,
    ) {
        let design = design::current();
        let now = Instant::now();
        let id = &to.line.row.identity;
        let Some((rank, _)) = self.shell.attention.first(id) else {
            return;
        };
        // One answer at a time, until it arrived or came back.
        let back = matches!(to.sent, Some(Sent::Refused(_)));
        let answered = self
            .shell
            .attention
            .chosen(id)
            .is_some_and(|chosen| chosen.held.is_some() || (chosen.failed.is_none() && !back));
        if answered {
            return;
        }
        self.measure_answer(id);
        let undo = Duration::from_millis(design.undo_ms);
        let linger = Duration::from_millis(design.linger_ms);
        let held = (!undo.is_zero()).then(|| now + undo);
        self.shell.attention.choose(Chosen {
            key: key.to_owned(),
            to: to.clone(),
            rank,
            held,
            lingers: now + undo + linger,
            failed: None,
            round,
        });
        match held {
            Some(_) => self.wake_attention(undo, cx),
            None => self.type_answer(to, key),
        }
        if !linger.is_zero() {
            self.wake_attention(undo + linger, cx);
        }
        cx.notify();
    }

    fn type_answer(&mut self, to: &Waiting, key: &str) {
        let stale = || crate::Error::Ssh("The connection changed; read it again".into());
        let id = &to.line.row.identity;
        let (_, address) = split_pane_identity(&id.pane);
        let typed = self
            .terminal_for(&id.host, id.kind)
            .filter(|view| view.live.connected && view.link.generation == to.generation)
            .and_then(|view| view.core.as_ref())
            .ok_or_else(stale)
            .and_then(|core| core.answer(address, to.ask.clone().ok_or_else(stale)?, key));
        if let Err(error) = typed {
            let why = sheprd_client::text::safe_text(&error.to_string(), 160);
            self.shell.attention.fail(id, why);
        }
    }

    /// Draws again after `wait`, and types the answers nobody took back.
    fn wake_attention(&self, wait: Duration, cx: &mut Context<Self>) {
        cx.spawn(async move |weak, cx| {
            cx.background_executor().timer(wait).await;
            let _ = weak.update(cx, |this, cx| {
                for chosen in this.shell.attention.due(Instant::now()) {
                    this.type_answer(&chosen.to, &chosen.key);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Types the answers that still have an Undo.
    pub(crate) fn type_held_answers(&mut self) {
        let now = Instant::now();
        self.shell.attention.end_undo(now);
        for chosen in self.shell.attention.due(now) {
            self.type_answer(&chosen.to, &chosen.key);
        }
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
