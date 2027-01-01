//! A recording that an earlier run dated by a clock that was plainly wrong, by more
//! than a day. The capture goes on with the right time, for every terminal has the
//! same; here the moments of this one go on at half their pace, as they do
//! everywhere else when the clock was ahead. Otherwise all that it shows from now on
//! would have one moment.

use super::Tape;
use crate::capture::pace::WRONG;
use yebisu_recall::model::{Event, Moment};

#[derive(Debug, Clone, Copy)]
pub(super) struct Late {
    /// The last moment of the recording, and what the clock showed when it went on.
    from: Moment,
    since: Moment,
    /// Where the gap begins that the start left, until it has come.
    heard: Option<Moment>,
    /// The recording does not say yet what the clock showed.
    untold: bool,
}

impl Tape {
    /// The moment that something has in this recording for which the capture gives
    /// `at`. A gap in `event` gets moments of the same kind.
    pub(super) fn go_on(&mut self, at: Moment, event: &mut Event) -> Moment {
        let last = self.held.back().copied().unwrap_or(self.cursor().at);
        if self.late.is_none() && last.since(at) > WRONG {
            self.late = Some(Late {
                from: last,
                since: at,
                heard: Some(self.heard_since(last)),
                untold: true,
            });
        }
        let paced = self.paced(at);
        if paced <= at {
            self.late = None;
            return at;
        }
        if let (Event::Gap(gap), Some(late)) = (event, &mut self.late) {
            let heard = late.heard.take();
            for moment in [&mut gap.from, &mut gap.to] {
                // One that is later was taken from the recording.
                if *moment <= at {
                    *moment = self.paced(*moment);
                }
            }
            gap.from = heard.map_or(gap.from, |heard| heard.min(gap.from));
        }
        paced
    }

    /// What the clock showed when this recording went on, once: whoever reads it learns
    /// that the time until its moments has nothing in it. Only behind a drawing, for
    /// until then the start owes one.
    pub(super) fn tells_clock(&mut self, drawn: bool) -> Option<Event> {
        let late = self.late.as_mut().filter(|late| drawn && late.untold)?;
        late.untold = false;
        Some(Event::Clock(late.since))
    }

    /// The same as [`go_on`](Self::go_on) for a moment that begins nothing.
    pub(super) fn paced(&self, at: Moment) -> Moment {
        let late = self.late.as_ref();
        late.map_or(at, |late| late.from.plus(at.since(late.since) / 2))
    }
}

#[cfg(test)]
#[path = "late_tests.rs"]
mod tests;
