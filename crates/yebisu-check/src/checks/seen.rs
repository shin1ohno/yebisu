//! The part of a record that a check looks at.
use super::{Moment, Pattern, cycle::Told, pattern};
use crate::{
    catalog::{Cycle, QUIET_MS, Question},
    event::{Event, Received, Stamped},
};

/// A host may note what it received this long before the app notes what caused
/// it.
pub(super) const RACE_MS: u64 = 20;

/// The events of one gesture attempt, or of a part of it, with what came before
/// for the state it started from.
#[derive(Clone, Copy, Debug)]
pub struct Seen<'a> {
    pub before: &'a [Stamped],
    pub events: &'a [Stamped],
    /// The time of the judgement, for what should have come by now.
    pub now: u64,
    /// `before` and `events` in one piece.
    record: &'a [Stamped],
    /// Where the gesture began in `record`, also for a part of it.
    gesture: usize,
    questions: &'a [Question],
    quiet_ms: u64,
    /// What earlier gestures left, and the cycle of this one.
    kept: &'a [Moment],
    cycle: Option<&'a Cycle>,
    told: Option<&'a Told>,
    /// A withheld text counts as the one that is asked for ([`Seen::maybe`]).
    guessing: bool,
}

impl<'a> Seen<'a> {
    pub fn new(record: &'a [Stamped], start: usize) -> Self {
        let start = start.min(record.len());
        Self {
            before: &record[..start],
            events: &record[start..],
            now: record.last().map_or(0, |event| event.ms),
            record,
            gesture: start,
            questions: &[],
            quiet_ms: QUIET_MS,
            kept: &[],
            cycle: None,
            told: None,
            guessing: false,
        }
    }
    /// The same events judged at `ms`.
    pub fn at(self, ms: u64) -> Self {
        Self {
            now: self.now.max(ms),
            ..self
        }
    }
    /// With the questions of the gesture, which say when an answer counts, and
    /// its quiet time.
    pub fn of(self, questions: &'a [Question], quiet_ms: u64) -> Self {
        Self {
            questions,
            quiet_ms,
            ..self
        }
    }
    /// With what earlier gestures of the session left.
    pub fn after(self, kept: &'a [Moment]) -> Self {
        Self { kept, ..self }
    }
    /// With the cycle that the gesture has.
    pub fn in_cycle(self, cycle: Option<&'a Cycle>) -> Self {
        Self { cycle, ..self }
    }
    /// With the rounds of it that were read already.
    pub(crate) fn with_rounds(self, told: Option<&'a Told>) -> Self {
        Self { told, ..self }
    }
    pub(super) fn told(&self) -> Option<&'a Told> {
        self.told.filter(|_| !self.guessing)
    }
    /// What tells one look at the record from another.
    pub(super) fn stands_at(&self) -> (usize, usize, u64) {
        (self.before.len(), self.events.len(), self.now)
    }
    pub(super) fn kept(&self) -> &'a [Moment] {
        self.kept
    }
    pub(crate) fn cycle(&self) -> Option<&'a Cycle> {
        self.cycle
    }
    /// The events from `from` on and before `to`. A part that has an end is
    /// over: what did not come in it will not come any more.
    pub(super) fn part(&self, from: usize, to: Option<usize>) -> Self {
        let base = self.before.len();
        let end = base + to.unwrap_or(self.events.len()).min(self.events.len());
        let from = (base + from).min(end);
        Self {
            before: &self.record[..from],
            events: &self.record[from..end],
            record: &self.record[..end],
            now: if to.is_some() { u64::MAX } else { self.now },
            ..*self
        }
    }
    /// The gesture as it stood at `now`, before the event at `end`.
    pub(crate) fn so_far(&self, end: usize, now: u64) -> Self {
        Self {
            now,
            ..self.part(0, Some(end))
        }
    }
    /// The same record after its end: nothing more will come.
    pub(super) fn closed(&self) -> Self {
        Self {
            now: u64::MAX,
            ..*self
        }
    }
    /// The whole gesture up to the end of this part.
    pub(super) fn whole_gesture(&self) -> Self {
        Self {
            before: &self.record[..self.gesture],
            events: &self.record[self.gesture..],
            ..*self
        }
    }
    /// Whether it begins later than the gesture.
    pub(super) fn is_part(&self) -> bool {
        self.before.len() > self.gesture
    }
    pub(super) fn question(&self, id: &str) -> Option<&'a Question> {
        self.questions.iter().find(|question| question.id == id)
    }

    /// Positions of the events `pattern` matches.
    pub(crate) fn hits(&self, pattern: &Pattern) -> Vec<usize> {
        pattern::hits(self, pattern)
    }
    /// Positions of the events that `pattern` may match too: their text was
    /// withheld, so nobody knows, and they decide nothing.
    pub(super) fn maybe(&self, pattern: &Pattern) -> Vec<usize> {
        let sure = self.hits(pattern);
        let guess = Self {
            guessing: true,
            ..*self
        };
        let mut all = guess.hits(pattern);
        all.retain(|hit| !sure.contains(hit));
        all
    }
    pub(super) fn is_guessing(&self) -> bool {
        self.guessing
    }
    pub(crate) fn first(&self, pattern: &Pattern) -> Option<usize> {
        self.hits(pattern).first().copied()
    }
    pub(crate) fn seq(&self, index: usize) -> u64 {
        self.events.get(index).map_or(0, |event| event.seq)
    }
    pub(crate) fn has_hole(&self) -> bool {
        self.events
            .iter()
            .any(|event| matches!(event.event, Event::Lost { .. }))
    }
    /// Nothing happened for the gesture's quiet time.
    pub(super) fn is_quiet(&self) -> bool {
        let last = self.events.iter().rev().find(|e| !e.event.is_passive());
        last.is_none_or(|last| self.now >= last.ms.saturating_add(self.quiet_ms))
    }
    /// The part as it stood with its last event: it is not over.
    pub(super) fn cut_short(&self) -> Self {
        Self {
            now: self.events.last().map_or(0, |event| event.ms),
            ..*self
        }
    }
    /// Where the part that the event at `index` begins really starts: what it
    /// caused on a host may be noted a moment before it. A switch or a break
    /// causes no input, and what a cause right before it explains is that one's.
    pub(super) fn begins_at(&self, index: usize) -> usize {
        let Some(first) = self.events.get(index) else {
            return index;
        };
        if !first.event.causes_input() {
            return index;
        }
        let caused = self.events[..index].iter().rev().take_while(|event| {
            event.ms + RACE_MS >= first.ms
                && match &event.event {
                    Event::Received { what, .. } => !matches!(
                        what,
                        Received::Key {
                            phase: crate::event::KeyPhase::Up,
                            ..
                        }
                    ),
                    Event::Request { .. } => true,
                    _ => false,
                }
        });
        let begin = index - caused.count();
        let explained = begin.checked_sub(1).is_some_and(|earlier| {
            let earlier = &self.events[earlier];
            earlier.event.causes_input() && self.events[begin].ms <= earlier.ms + RACE_MS
        });
        if explained { index } else { begin }
    }
}
