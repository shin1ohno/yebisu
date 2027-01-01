//! A terminal of which only the screen is read from time to time. The capture says
//! of every look that what came since the last one is not recorded. Looks come four
//! times a second, and it is one loss: gaps that touch are put together here, and
//! written once, at the latest at the end of the segment, so that none has a screen
//! whose gap is in another file.
//!
//! Until then `meta` says since when this goes on, and no promise of
//! [`super::super::heard`] reaches beyond its start. When the recorder is killed the
//! next one writes the gap, up to the last screen that is there.

use super::Tape;
use crate::store::Shared;
use yebisu_recall::model::{Event, Gap, GapCause, Moment};

/// What was not written yet.
#[derive(Default)]
pub(super) struct Looks {
    open: Option<Gap>,
    /// Everything up to here was given or declared, see [`Tape::heard`].
    heard: Moment,
}

impl Looks {
    /// Nothing that came later may count as complete.
    pub fn since(&self) -> Option<Moment> {
        self.open.map(|gap| Moment(gap.from.0 + 1))
    }

    pub fn hear(&mut self, until: Moment) {
        self.heard = until;
    }

    /// Makes `gap` a part of the open one where they touch. `anyway`: also where they
    /// do not.
    fn join(&mut self, gap: Gap, anyway: bool) -> bool {
        let Some(open) = &mut self.open else {
            return false;
        };
        let touches = anyway || (gap.from <= open.to && gap.to >= open.from);
        if touches {
            open.from = open.from.min(gap.from);
            open.to = open.to.max(gap.to);
        }
        touches
    }
}

/// The gap between two looks.
fn between_looks(event: &Event) -> Option<Gap> {
    match event {
        Event::Gap(gap) if gap.cause == GapCause::ScreensOnly && gap.lines != Some(0) => Some(*gap),
        _ => None,
    }
}

/// Whether an event can come from a terminal that is only looked at.
fn goes_on_beside(event: &Event) -> bool {
    !matches!(
        event,
        Event::Output(_) | Event::Gap(_) | Event::Ended { .. } | Event::Paused | Event::Resumed
    )
}

impl Tape {
    /// Takes the gap between two looks. False for any other event, before which the
    /// stretch is over unless the event goes on beside it.
    pub(super) fn looks_on(&mut self, cx: &Shared, event: &Event) -> bool {
        let Some(gap) = between_looks(event) else {
            if !goes_on_beside(event) {
                self.tell_looks(cx);
            }
            return false;
        };
        if !self.looks.join(gap, false) {
            self.tell_looks(cx);
            // A disk that did not take the last one gets both as one.
            if !self.looks.join(gap, true) {
                self.looks.open = Some(gap);
            }
        }
        self.say_since(self.looks.open.map(|gap| gap.from));
        true
    }

    /// What a recorder that was killed between two looks has left.
    pub(super) fn recall_looks(&mut self) {
        let to = self.cursor().at;
        let since = self.meta.aside.filter(|since| *since <= to);
        self.looks.open = since.map(|from| Gap {
            cause: GapCause::ScreensOnly,
            from,
            to,
            lines: None,
        });
    }

    /// Until when the recording knows what it lacks, if that is later than what was
    /// promised.
    pub(super) fn looked_until(&self) -> Option<Moment> {
        self.looks.open.map(|gap| gap.to)
    }

    /// Writes the gap of the looks so far, if there is one. One that the disk does
    /// not take stays open, and so does one that would go with a debt.
    pub(super) fn tell_looks(&mut self, cx: &Shared) {
        if self.owes.is_some() {
            return;
        }
        let Some(gap) = self.looks.open.take() else {
            return;
        };
        let at = self.cursor().at.max(gap.to);
        if self.put(cx, at, Event::Gap(gap)).is_ok() {
            self.say_since(None);
        } else {
            self.looks.open = Some(gap);
        }
    }

    /// Writes it once the capture has found that nothing came after it.
    pub(super) fn end_looks(&mut self, cx: &Shared) {
        let is_over = |gap: Gap| self.looks.heard > gap.to;
        if self.held.is_empty() && self.looks.open.is_some_and(is_over) {
            self.tell_looks(cx);
        }
    }

    fn say_since(&mut self, since: Option<Moment>) {
        if self.meta.aside != since {
            self.meta.aside = since;
            self.meta_stale = true;
        }
    }
}

#[cfg(test)]
#[path = "looks_tests.rs"]
mod tests;
