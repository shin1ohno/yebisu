//! What the cards remember between frames: who came first, where each card
//! stands since when, and the answers that are not on their way yet.
//!
//! A card types into someone's agent, so a tap must mean what its finger
//! aimed at. Two rules keep it so: a card that moved or changed takes no tap
//! until it stood still for `guard`, and nothing moves while a finger is
//! down.
use super::Waiting;
use crate::shell::sidebar::AgentIdentity;
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};

/// A finger that neither tapped nor scrolled is forgotten after this.
pub(super) const FINGER: Duration = Duration::from_millis(600);
/// The inbox does not cover a terminal someone types in.
pub(super) const TYPING: Duration = Duration::from_millis(1500);

/// A card where it was drawn last.
#[derive(Debug, PartialEq)]
struct Placed {
    id: AgentIdentity,
    /// Of everything a tap on it depends on.
    print: u64,
    since: Instant,
}

/// The user's answer to a card, until its agent goes on or asks again.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Chosen {
    pub(super) key: String,
    pub(super) to: Waiting,
    pub(super) rank: u64,
    /// Not typed before this; an Undo until then forgets it.
    pub(super) held: Option<Instant>,
    /// The card keeps its place until then.
    pub(super) lingers: Instant,
    /// Why it never left this device.
    pub(super) failed: Option<String>,
}

/// The inbox over the terminal, put aside.
#[derive(Clone, Debug, PartialEq)]
enum Aside {
    /// By the user: back with the next question.
    Closed(u64),
    /// For this agent's terminal: back when it waits no more.
    Opened(AgentIdentity),
}

#[derive(Debug, Default)]
pub(crate) struct AttentionState {
    /// When each waiting agent was first drawn as waiting, and its rank.
    first: BTreeMap<AgentIdentity, (u64, Instant)>,
    counter: u64,
    arrivals: u64,
    drawn: Vec<Placed>,
    chosen: BTreeMap<AgentIdentity, Chosen>,
    pub(super) expanded: BTreeSet<AgentIdentity>,
    aside: Option<Aside>,
    /// The user asked for the list, whatever the design does by itself.
    asked: bool,
    /// The inbox covers the terminal now, and what it covered.
    pub(super) covers: Option<(u64, Option<String>)>,
    finger: Option<Instant>,
    typed: Option<Instant>,
    /// The cards and the AGENTS rows drawn last, for a finger that is down.
    pub(super) still: Vec<Waiting>,
    pub(super) alerts: super::alert::Alerts,
    /// The agent that is answered with words in the terminal above the dock.
    pub(super) written_to: Option<AgentIdentity>,
    rows: Vec<AgentIdentity>,
}

impl AttentionState {
    /// Keeps the arrival order: an agent that starts to wait goes last.
    pub(super) fn arrive(&mut self, waiting: &[AgentIdentity], now: Instant) {
        self.first.retain(|id, _| waiting.contains(id));
        self.expanded.retain(|id| waiting.contains(id));
        for id in waiting {
            if !self.first.contains_key(id) {
                self.counter += 1;
                self.arrivals += 1;
                self.first.insert(id.clone(), (self.counter, now));
            }
        }
        if let Some(Aside::Opened(id)) = &self.aside
            && !waiting.contains(id)
        {
            self.aside = None;
        }
    }

    pub(super) fn first(&self, id: &AgentIdentity) -> Option<(u64, Instant)> {
        self.first.get(id).copied()
    }

    /// "Later": the agent goes behind the others and keeps its waiting time.
    pub(super) fn put_last(&mut self, id: &AgentIdentity) {
        self.counter += 1;
        if let Some((rank, _)) = self.first.get_mut(id) {
            *rank = self.counter;
        }
    }

    /// Notes what this frame draws, top to bottom. A card that is new, or
    /// that anything above it moved, stands there since now. Whether any does.
    pub(super) fn draws(&mut self, cards: Vec<(AgentIdentity, u64)>, now: Instant) -> bool {
        let mut stands = true;
        let place = |(index, (id, print)): (usize, (AgentIdentity, u64))| {
            let before = self.drawn.get(index);
            let before = before.filter(|old| old.id == id && old.print == print);
            stands &= before.is_some();
            let since = before.filter(|_| stands).map_or(now, |old| old.since);
            Placed { id, print, since }
        };
        self.drawn = cards.into_iter().enumerate().map(place).collect();
        !stands
    }

    /// Whether a tap on this card now means it: it stood here, saying the
    /// same, for as long as a finger needs to arrive.
    pub(super) fn stands(&self, id: &AgentIdentity, guard: Duration, now: Instant) -> bool {
        self.drawn
            .iter()
            .find(|card| card.id == *id)
            .is_some_and(|card| now.saturating_duration_since(card.since) >= guard)
    }

    /// A finger came down on a list: what it aims at stays until it lifts.
    pub(crate) fn finger_down(&mut self, now: Instant) {
        self.finger = Some(now);
    }

    pub(crate) fn finger_up(&mut self) {
        self.finger = None;
    }

    pub(super) fn is_touched(&self, now: Instant) -> bool {
        self.finger
            .is_some_and(|down| now.saturating_duration_since(down) < FINGER)
    }

    /// The AGENTS rows in the order they are drawn: under a finger the last
    /// one, with new rows at the end.
    pub(crate) fn rows<T>(
        &mut self,
        mut rows: Vec<T>,
        id: impl Fn(&T) -> Option<&AgentIdentity>,
        now: Instant,
    ) -> Vec<T> {
        if self.is_touched(now) {
            let at = |row: &T| self.rows.iter().position(|old| Some(old) == id(row));
            rows.sort_by_key(|row| at(row).unwrap_or(usize::MAX));
        }
        self.rows = rows.iter().filter_map(|row| id(row).cloned()).collect();
        rows
    }

    pub(super) fn choose(&mut self, chosen: Chosen) {
        let id = chosen.to.line.row.identity.clone();
        self.chosen.insert(id, chosen);
    }

    pub(super) fn chosen(&self, id: &AgentIdentity) -> Option<&Chosen> {
        self.chosen.get(id)
    }

    pub(super) fn undo(&mut self, id: &AgentIdentity) -> bool {
        let held = self.chosen(id).is_some_and(|chosen| chosen.held.is_some());
        if held {
            self.chosen.remove(id);
        }
        held
    }

    /// The answers whose time for an Undo is over, in the order given.
    pub(super) fn due(&mut self, now: Instant) -> Vec<Chosen> {
        let mut due: Vec<Chosen> = Vec::new();
        for chosen in self.chosen.values_mut() {
            if chosen.held.is_some_and(|until| until <= now) {
                due.push(chosen.clone());
                chosen.held = None;
            }
        }
        due.sort_by_key(|chosen| chosen.held);
        due
    }

    pub(super) fn fail(&mut self, id: &AgentIdentity, why: String) {
        if let Some(chosen) = self.chosen.get_mut(id) {
            chosen.failed = Some(why);
        }
    }

    /// Forgets the answers no card shows any more; `sending` tells which are
    /// on their way.
    pub(super) fn prune(&mut self, now: Instant, sending: impl Fn(&AgentIdentity) -> bool) {
        let first = &self.first;
        self.chosen.retain(|id, chosen| {
            let failed = chosen.failed.is_some() && first.contains_key(id);
            chosen.held.is_some() || chosen.lingers > now || failed || sending(id)
        });
    }

    /// Answered cards that keep their place though their agent went on.
    pub(super) fn lingering(&self, now: Instant) -> impl Iterator<Item = &Chosen> {
        let stays = move |chosen: &&Chosen| chosen.held.is_none() && chosen.lingers > now;
        self.chosen.values().filter(stays)
    }

    pub(crate) fn typed(&mut self, now: Instant) {
        self.typed = Some(now);
    }

    pub(super) fn is_typing(&self, now: Instant) -> bool {
        self.typed
            .is_some_and(|at| now.saturating_duration_since(at) < TYPING)
    }

    pub(crate) fn dismiss(&mut self) {
        self.asked = false;
        self.aside = Some(Aside::Closed(self.arrivals));
    }

    pub(super) fn dismiss_for(&mut self, id: &AgentIdentity) {
        self.asked = false;
        self.aside = Some(Aside::Opened(id.clone()));
    }

    pub(super) fn ask_for_list(&mut self) {
        self.asked = true;
        self.aside = None;
    }

    pub(super) fn is_asked_for(&self) -> bool {
        self.asked
    }

    pub(crate) fn is_dismissed(&self) -> bool {
        match &self.aside {
            Some(Aside::Closed(arrivals)) => *arrivals == self.arrivals,
            Some(Aside::Opened(_)) => true,
            None => false,
        }
    }
}
