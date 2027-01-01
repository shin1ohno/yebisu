//! The notices of one device, one entry per question. Pure state: the planner
//! starts what [`Queue::next`] returns and reports with [`Queue::finish`].
//!
//! A question is in line, on its way, waiting for another round, or at rest.
//! It is on its way at most once, so whatever comes next about it, waits.
//!
//! The idea of one ordered outbox per device follows the pinned fork's
//! `sheprd-remote-control/src/server/notifier.rs` (see PROVENANCE.tsv).

use super::{Pace, stop::Stop};
use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
};
use tokio::{sync::watch, time::Instant};
use yebisu_bell_core::{card::Card, desk::Closed, id::QuestionId};

/// Questions one device is told about at once. All hosts together stay far
/// below; beyond it the planner records what it does not tell.
pub(super) const MAX_NOTICES: usize = 1_024;
/// How often the end of a question is tried again before it is given up, about
/// an hour. The old notice then stays, and its answer is refused by the origin.
const GONE_ROUNDS: usize = 60;

/// What to send next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Notice {
    Ask(Arc<Card>),
    Gone(Arc<Card>, Closed),
    /// The device was removed; see [`Queue::leave`].
    Farewell(Arc<Card>),
}

/// A notice on its way.
#[derive(Debug)]
pub(super) struct Next {
    pub(super) question: QuestionId,
    pub(super) notice: Notice,
    /// All attempts of an earlier push about the same thing failed.
    pub(super) repeated: bool,
    /// See [`Queue::hush`].
    pub(super) silent: bool,
    /// Requested when the question closes.
    pub(super) stop: Stop,
}

/// How sending ended, as far as the line is concerned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct End {
    /// The device may have it.
    pub(super) reached: bool,
    pub(super) again: Again,
}

/// Whether another round may succeed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Again {
    Never,
    /// After a pause.
    Later(Trouble),
    /// At once and from the start: the device has another token by now.
    Anew,
}

/// Whose trouble it was, and so what can end the pause before its time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Trouble {
    /// This device's: nothing can.
    Device,
    /// Apple's: another push that gets through.
    Apple,
    /// There was no way to Apple: also one that is found.
    Way,
}

/// What became of a question that closed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Closing {
    /// Nothing to add: an end notice is in line, or none is needed.
    Settled,
    /// No attempt was ever made. This is to be recorded.
    NeverSent(Arc<Card>),
}

#[derive(Debug)]
enum Phase {
    InLine,
    OnItsWay {
        gone: bool,
        /// Tells the sender that the question closed.
        stop: watch::Sender<bool>,
    },
    Later {
        due: Instant,
        trouble: Trouble,
    },
    /// Sent, or refused in a way that a repetition cannot change.
    AtRest,
}

#[derive(Debug)]
struct Entry {
    card: Arc<Card>,
    closed: Option<Closed>,
    phase: Phase,
    tried: bool,
    reached: bool,
    silent: bool,
    round: usize,
    /// The last word about it is on its way.
    farewell: bool,
}

impl Entry {
    fn waits_for_way(&self) -> bool {
        matches!(
            self.phase,
            Phase::Later {
                trouble: Trouble::Way,
                ..
            }
        )
    }
}

#[derive(Debug, Default)]
pub(super) struct Queue {
    entries: HashMap<QuestionId, Entry>,
    line: VecDeque<QuestionId>,
    on_their_way: usize,
    /// The device was removed.
    leaving: bool,
}

impl Queue {
    /// Puts a new question in line, now or when it is `due`. False when there is
    /// no room.
    pub(super) fn ask(&mut self, card: Arc<Card>, due: Option<Instant>) -> bool {
        if self.entries.contains_key(&card.question) {
            return true;
        }
        if self.entries.len() >= MAX_NOTICES {
            return false;
        }
        let phase = match due {
            Some(due) => Phase::Later {
                due,
                trouble: Trouble::Device,
            },
            None => {
                self.line.push_back(card.question);
                Phase::InLine
            }
        };
        self.entries.insert(
            card.question,
            Entry {
                card,
                closed: None,
                phase,
                tried: false,
                reached: false,
                silent: false,
                round: 0,
                farewell: false,
            },
        );
        true
    }

    /// The device was alerted for this question under another number, so it gets
    /// this one without a sound.
    pub(super) fn hush(&mut self, question: &QuestionId) {
        if let Some(entry) = self.entries.get_mut(question) {
            entry.silent = true;
        }
    }

    /// Whether the device may have the notice of an open question, or gets it now.
    pub(super) fn may_show(&self, question: &QuestionId) -> bool {
        self.entries
            .get(question)
            .is_some_and(|entry| entry.reached || matches!(entry.phase, Phase::OnItsWay { .. }))
    }

    pub(super) fn close(&mut self, question: &QuestionId, reason: Closed) -> Closing {
        let Some(entry) = self.entries.get_mut(question) else {
            return Closing::Settled;
        };
        if entry.closed.is_some() {
            return Closing::Settled;
        }
        entry.closed = Some(reason);
        entry.round = 0;
        if let Phase::OnItsWay { stop, .. } = &entry.phase {
            stop.send_replace(true);
            return Closing::Settled;
        }
        if entry.reached {
            if !matches!(entry.phase, Phase::InLine) {
                entry.phase = Phase::InLine;
                self.line.push_back(*question);
            }
            return Closing::Settled;
        }
        // The device never had it, so there is nothing to replace.
        let tried = entry.tried;
        self.line.retain(|waiting| waiting != question);
        match self.entries.remove(question) {
            Some(entry) if !tried => Closing::NeverSent(entry.card),
            _ => Closing::Settled,
        }
    }

    /// The next notice to send, when one is due and fewer than `together` are on
    /// their way.
    pub(super) fn next(&mut self, together: usize) -> Option<Next> {
        if self.on_their_way >= together {
            return None;
        }
        while let Some(question) = self.line.pop_front() {
            let Some(entry) = self.entries.get_mut(&question) else {
                continue;
            };
            let card = entry.card.clone();
            entry.farewell = self.leaving;
            let (notice, gone) = match entry.closed {
                _ if self.leaving => (Notice::Farewell(card), true),
                Some(reason) => (Notice::Gone(card, reason), true),
                None => (Notice::Ask(card), false),
            };
            let (sender, stop) = Stop::new();
            entry.phase = Phase::OnItsWay { gone, stop: sender };
            entry.tried = true;
            self.on_their_way += 1;
            return Some(Next {
                question,
                notice,
                repeated: entry.round > 0,
                silent: entry.silent,
                stop,
            });
        }
        None
    }

    pub(super) fn finish(&mut self, question: &QuestionId, end: End, now: Instant, pace: &Pace) {
        let Some(entry) = self.entries.get_mut(question) else {
            return;
        };
        let Phase::OnItsWay { gone, .. } = entry.phase else {
            return;
        };
        self.on_their_way = self.on_their_way.saturating_sub(1);
        entry.reached |= end.reached;
        if self.leaving {
            if entry.reached && !entry.farewell {
                entry.phase = Phase::InLine;
                self.line.push_back(*question);
            } else {
                self.entries.remove(question);
            }
            return;
        }
        let settled = match (gone, entry.closed) {
            // Closed while the question itself was on its way.
            (false, Some(_)) if entry.reached => {
                entry.phase = Phase::InLine;
                self.line.push_back(*question);
                return;
            }
            (false, Some(_)) => true,
            (false, None) => false,
            (true, _) => end.again == Again::Never || entry.round >= GONE_ROUNDS,
        };
        if settled {
            self.entries.remove(question);
            return;
        }
        if end.again == Again::Anew {
            entry.round = 0;
            entry.phase = Phase::InLine;
            self.line.push_back(*question);
            return;
        }
        let pause = pace.again.get(entry.round).or(pace.again.last());
        entry.phase = match (end.again, pause) {
            (Again::Later(trouble), Some(pause)) => Phase::Later {
                due: now + *pause,
                trouble,
            },
            _ => Phase::AtRest,
        };
        entry.round += 1;
    }

    /// Puts back in line what waited until `now`.
    pub(super) fn wake(&mut self, now: Instant) {
        self.requeue(|entry| matches!(entry.phase, Phase::Later { due, .. } if due <= now));
    }

    /// Apple takes pushes again, so what an outage held back need not wait.
    pub(super) fn outage_over(&mut self) {
        self.requeue(|entry| {
            matches!(entry.phase, Phase::Later { trouble, .. } if trouble != Trouble::Device)
        });
    }

    /// Whether something waits only for a way to Apple.
    pub(super) fn waits_for_way(&self) -> bool {
        self.entries.values().any(Entry::waits_for_way)
    }

    /// There is a way to Apple again. Nothing is known about Apple itself.
    pub(super) fn way_found(&mut self) {
        self.requeue(Entry::waits_for_way);
    }

    /// The device has another alert token, so what never reached it may now.
    /// What is on its way to the old one comes back as [`Again::Anew`].
    pub(super) fn token_changed(&mut self) {
        self.requeue(|entry| {
            entry.tried
                && !entry.reached
                && matches!(entry.phase, Phase::Later { .. } | Phase::AtRest)
        });
    }

    fn requeue(&mut self, due: impl Fn(&Entry) -> bool) {
        let mut ready: Vec<_> = self
            .entries
            .iter_mut()
            .filter(|(_, entry)| due(entry))
            .map(|(question, entry)| {
                entry.phase = Phase::InLine;
                (entry.card.asked_ms, *question)
            })
            .collect();
        ready.sort_unstable();
        self.line
            .extend(ready.into_iter().map(|(_, question)| question));
    }

    /// The device was removed. What is under way is called back, and what it never
    /// got it does not get any more. What it may have gets one last word in its
    /// place, once: also what still waits at Apple for a device without network.
    pub(super) fn leave(&mut self) {
        self.leaving = true;
        self.line.clear();
        self.entries.retain(|_, entry| {
            if let Phase::OnItsWay { stop, .. } = &entry.phase {
                stop.send_replace(true);
                return true;
            }
            entry.reached
        });
        self.requeue(|entry| !matches!(entry.phase, Phase::OnItsWay { .. }));
    }

    /// When [`Self::wake`] has something to do.
    pub(super) fn next_wake(&self) -> Option<Instant> {
        self.entries
            .values()
            .filter_map(|entry| match entry.phase {
                Phase::Later { due, .. } => Some(due),
                _ => None,
            })
            .min()
    }

    /// Nothing in line and nothing on its way.
    pub(super) fn is_idle(&self) -> bool {
        self.line.is_empty() && self.on_their_way == 0
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
