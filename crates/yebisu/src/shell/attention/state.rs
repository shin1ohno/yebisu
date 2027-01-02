//! What the cards remember between frames: who came first, where each card
//! stands since when, and the answers that are not on their way yet.
//!
//! A card types into someone's agent, so a tap must mean what its finger
//! aimed at. Two rules keep it so: a card that came, moved or changed takes
//! no tap until it stood still in sight for `guard`, and nothing moves while a
//! finger is down.
use super::{
    Waiting,
    fitting::{Below, Hidden},
};
use crate::shell::sidebar::AgentIdentity;
use gpui::ScrollHandle;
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
    /// The tap that answered others as well (`together.rs`).
    pub(super) round: Option<u64>,
}

/// The inbox over the terminal, put aside.
#[derive(Clone, Debug, PartialEq)]
enum Aside {
    /// By the user: back with the next question.
    Closed(u64),
    /// For this agent's terminal: back when it waits no more.
    Opened(AgentIdentity),
}

/// How much of the docked question was on the screen. A longer one than the
/// dock has room for scrolls, and its answers wait for its end.
#[derive(Debug, Default)]
pub(super) struct Reading {
    id: Option<AgentIdentity>,
    /// Of its words and of how they break.
    print: u64,
    pub(super) scroll: ScrollHandle,
    /// Its last line was on the screen, where a finger moved it.
    pub(super) is_read: bool,
    /// What the last frame had in the place of its answers.
    pub(super) below: Below,
}

impl Reading {
    /// Where in its words the screen is, when they are `over` points higher
    /// than the room beside the answers.
    pub(super) fn look(&mut self, over: f32) -> Hidden {
        let above = (-f32::from(self.scroll.offset().y)).clamp(0., over.max(0.));
        let below = over - above;
        self.is_read |= below <= 1.;
        Hidden { above, below }
    }

    /// Goes on by a little less than what is on the screen.
    pub(super) fn turn(&self) {
        let page = self.scroll.bounds().size.height * 0.85;
        let end = -self.scroll.max_offset().y;
        let mut offset = self.scroll.offset();
        offset.y = (offset.y - page).max(end);
        self.scroll.set_offset(offset);
    }
}

#[derive(Debug, Default)]
pub(crate) struct AttentionState {
    /// When each waiting agent was first drawn as waiting, and its rank.
    first: BTreeMap<AgentIdentity, (u64, Instant)>,
    counter: u64,
    arrivals: u64,
    drawn: Vec<Placed>,
    /// The frame that is built, or the last one until then, drew them.
    in_sight: bool,
    chosen: BTreeMap<AgentIdentity, Chosen>,
    pub(super) expanded: BTreeSet<AgentIdentity>,
    pub(super) sharing: super::together::Sharing,
    pub(super) reading: Reading,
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
    /// The shown agent, while it asks more than fits above the dock.
    pub(super) too_long: Option<AgentIdentity>,
    /// The room that the dock and the title over the terminal took from it in
    /// the last frame.
    pub(super) dock_room: f32,
    pub(crate) title_room: f32,
    rows: Vec<AgentIdentity>,
}

impl AttentionState {
    /// Another design is drawn: nothing of the last one's cards stays, and
    /// whoever waits already is no news. What covers the terminal goes with
    /// the next frame, which gives the keys back (`Smoke::sync_inbox`).
    pub(crate) fn start_over(&mut self) {
        *self = Self {
            covers: self.covers.take(),
            typed: self.typed,
            ..Self::default()
        };
    }

    /// Keeps the arrival order: an agent that starts to wait goes last.
    pub(super) fn arrive(&mut self, waiting: &[AgentIdentity], now: Instant) {
        self.first.retain(|id, _| waiting.contains(id));
        self.expanded.retain(|id| waiting.contains(id));
        self.sharing.retain(waiting);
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

    /// A frame is built. The cards that the last one left out come back as new
    /// ones: a finger on its way meant what was in their place.
    pub(crate) fn begin_frame(&mut self) {
        if !std::mem::take(&mut self.in_sight) {
            self.drawn.clear();
        }
    }

    /// Notes what this frame draws, top to bottom. A card that is new, or
    /// that anything above it moved, stands there since now. Whether any does.
    pub(super) fn draws(&mut self, cards: Vec<(AgentIdentity, u64)>, now: Instant) -> bool {
        self.in_sight = true;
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

    /// The docked question, of which `print` tells the words and their breaks:
    /// another one begins at its first line.
    pub(super) fn reads(&mut self, id: &AgentIdentity, print: u64) {
        if self.reading.id.as_ref() != Some(id) || self.reading.print != print {
            self.reading = Reading {
                id: Some(id.clone()),
                print,
                ..Reading::default()
            };
        }
    }

    /// Whether the answers of this docked card are still to come.
    pub(super) fn reads_on(&self, id: &AgentIdentity) -> bool {
        self.reading.id.as_ref() == Some(id) && self.reading.below != Below::Answers
    }

    /// No card is docked.
    pub(super) fn reads_nothing(&mut self) {
        self.reading = Reading::default();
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
        if chosen.round.is_none() {
            self.sharing.leaves_round(&id);
        }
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

    /// Nobody can take an answer back any more.
    pub(super) fn end_undo(&mut self, now: Instant) {
        for held in self.chosen.values_mut().filter_map(|c| c.held.as_mut()) {
            *held = now;
        }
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
    /// on their way, and `asks_again` who has another question by now: that
    /// one is not answered yet, whatever the others of its last card wait for.
    pub(super) fn prune(
        &mut self,
        now: Instant,
        sending: impl Fn(&AgentIdentity) -> bool,
        asks_again: impl Fn(&AgentIdentity) -> bool,
    ) {
        let first = &self.first;
        let sharing = &self.sharing;
        self.chosen.retain(|id, chosen| {
            let failed = chosen.failed.is_some() && first.contains_key(id);
            let others = sharing.is_busy(chosen.round) && !asks_again(id);
            let waits = failed || sending(id) || others;
            chosen.held.is_some() || chosen.lingers > now || waits
        });
    }

    /// Answered cards that keep their place though their agent went on: for a
    /// time, or until the others of their card have their answer too.
    pub(super) fn lingering(&self, now: Instant) -> impl Iterator<Item = &Chosen> {
        let stays = move |chosen: &&Chosen| {
            chosen.held.is_none() && (chosen.lingers > now || self.sharing.is_busy(chosen.round))
        };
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
