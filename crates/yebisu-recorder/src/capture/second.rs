//! A second stream beside the main one, for as long as it takes to see that
//! both say the same: then the core's own drawing of the screen is compared
//! with the recorded one.

use super::{
    screen::{Screen, compare, is_reflowed},
    terminal::{Desk, Stream, Tracked},
};
use crate::core::{
    hearing::allow,
    link::{Channel, Opening},
    paint::Piece,
    wire::{Attached, Refusal},
};
use std::time::{Duration, Instant};
use yebisu_recall::model::{Event, Gap, GapCause, Moment, PaintReason};

/// Output goes to both streams in one step, so after a silence both have the
/// same, and also when this much output is the same on both. A comparison that
/// was too quick is only made again ([`DOUBT`]).
const SILENCE: Duration = Duration::from_millis(8);
const SAME: usize = 64;
/// Screens have to differ for so long before it counts.
const DOUBT: Duration = Duration::from_millis(500);
/// How long to wait for such a moment.
const PATIENCE: Duration = Duration::from_secs(3);
/// Output kept for the comparison.
const MOST: usize = 1 << 20;
/// After an attempt that never found one.
const PAUSE: Duration = Duration::from_secs(20);
/// A size that has changed is compared after this, when its program has drawn for it:
/// the change may stand at a wrong place ([`super::order`]), and is soon put right.
const DRAWS: Duration = Duration::from_millis(300);
/// A screen that changes and cannot be compared for so many intervals, or for
/// so long, is said to be unaudited.
const INTERVALS: u32 = 3;
const OVERDUE: Duration = Duration::from_secs(30);

pub(super) struct Second {
    since: Instant,
    /// The core drew after this.
    asked: Moment,
    stream: Option<Stream>,
    size: (u16, u16),
    /// The core's drawing and what came after it.
    paint: Vec<u8>,
    fresh: Vec<u8>,
    /// What came on the main stream since the second one was opened.
    beside: Vec<u8>,
    /// When the screens were first seen to differ.
    differs: Option<Instant>,
}

impl Second {
    pub fn is_on(&self, channel: Channel) -> bool {
        self.stream.as_ref().is_some_and(|s| s.channel == channel)
    }

    /// Bytes held for it, the paint apart, which the detector has bounded.
    #[cfg(test)]
    pub fn holds(&self) -> usize {
        self.beside.len() + self.fresh.len()
    }

    fn is_too_much(&self) -> bool {
        self.beside.len().max(self.fresh.len()) > MOST
    }

    /// Both streams have brought the same since the core drew.
    fn agrees(&self) -> bool {
        !self.paint.is_empty() && self.beside.ends_with(&self.fresh)
    }
}

impl Tracked {
    /// Whether its screen has gone uncompared for `every`, or has another size now.
    pub fn is_due(&self, every: Duration) -> bool {
        let is_time = match self.turned {
            Some(at) => at.elapsed() > DRAWS.min(every),
            None => self.checked.elapsed() > every,
        };
        self.touched && is_time && self.is_steady()
    }

    /// Recorded without a question open.
    fn is_steady(&self) -> bool {
        self.runs()
            && self.lost.is_none()
            && self.second.is_none()
            && self.paused.is_none_or(|until| until <= Instant::now())
            && !self.is_asking()
            && self.main.as_ref().is_some_and(|m| m.painted && !m.stale)
    }

    pub fn check(&mut self, desk: &mut Desk<'_>) {
        // Even a second observer that comes and goes may move something.
        let Some(core) = desk.core.filter(|core| self.may_watch(core)) else {
            self.paused = Some(Instant::now() + PAUSE);
            return;
        };
        let opening = Opening::Check;
        if core.attach(&self.address, 0, opening, desk.at).is_ok() {
            self.second = Some(Second {
                since: Instant::now(),
                asked: desk.at,
                stream: None,
                size: self.size,
                paint: Vec::new(),
                fresh: Vec::new(),
                beside: Vec::new(),
                differs: None,
            });
        }
    }

    pub fn attached_second(
        &mut self,
        desk: &mut Desk<'_>,
        channel: Option<Channel>,
        result: Result<Box<Attached>, Refusal>,
    ) {
        let size = |attached: &Attached| (attached.terminal.cols, attached.terminal.rows);
        if result.as_ref().is_ok_and(|now| size(now) == self.size) {
            // No other size has come before what was read so far.
            self.release(desk);
        }
        match (&mut self.second, channel, result) {
            (Some(second), Some(channel), Ok(attached))
                if second.stream.is_none() && size(&attached) == second.size =>
            {
                let asked = second.asked;
                let stream = Stream::new(channel, attached.size_control, asked, desk.at);
                second.stream = Some(stream);
            }
            // It came too late, or in the middle of a change of size.
            (_, channel, _) => {
                if let Some(channel) = channel {
                    self.leave(desk, channel);
                }
                self.drop_second(desk);
            }
        }
    }

    pub fn drop_second(&mut self, desk: &mut Desk<'_>) {
        if let Some(stream) = self.second.take().and_then(|second| second.stream) {
            self.leave(desk, stream.channel);
        }
    }

    /// What came on the main stream since the second one was opened.
    pub fn beside(&mut self, desk: &mut Desk<'_>, bytes: &[u8]) {
        let Some(second) = self.second.as_mut().filter(|s| s.stream.is_some()) else {
            return;
        };
        second.beside.extend_from_slice(bytes);
        if second.is_too_much() {
            self.put_off(desk);
        }
    }

    pub fn second_data(&mut self, desk: &mut Desk<'_>, bytes: &[u8]) {
        let mut pieces = Vec::new();
        let Some(second) = &mut self.second else {
            return;
        };
        if let Some(stream) = &mut second.stream {
            stream.arrived = Instant::now();
            stream.detector.feed(bytes, &mut pieces);
        }
        for piece in pieces {
            match piece {
                Piece::Paint(paint) if second.paint.is_empty() => second.paint = paint,
                Piece::Output(bytes) if !second.paint.is_empty() => second.fresh.extend(bytes),
                // The core had to draw again, or could not draw at all.
                _ => {
                    self.put_off(desk);
                    return;
                }
            }
        }
        if second.is_too_much() {
            self.put_off(desk);
        }
    }

    /// It did not come about, and is tried again before long.
    fn put_off(&mut self, desk: &mut Desk<'_>) {
        self.drop_second(desk);
        self.paused = Some(Instant::now() + PAUSE);
    }

    /// Looks whether the two streams agree by now. `waits`: output of a stream
    /// is still in the queue.
    pub fn second_tick(&mut self, desk: &mut Desk<'_>, waits: &dyn Fn(Channel) -> bool) {
        self.own_up(desk, waits);
        let (Some(second), Some(main)) = (&self.second, &self.main) else {
            return;
        };
        let silent = |stream: &Stream| stream.arrived.elapsed() > SILENCE;
        let level = second.stream.as_ref().is_some_and(|stream| {
            [main, stream]
                .iter()
                .all(|one| !one.detector.holds() && !waits(one.channel))
                && (second.fresh.len() >= SAME || silent(main) && silent(stream))
        });
        let settled = second.differs.is_none_or(|since| since.elapsed() > DOUBT);
        if level && self.held.is_none() && settled && second.agrees() {
            self.judge(desk);
        } else if second.since.elapsed() > PATIENCE {
            self.put_off(desk);
        }
    }

    /// Says that a screen which changes has not been compared for a long time.
    /// Not while output waits that came before now.
    fn own_up(&mut self, desk: &mut Desk<'_>, waits: &dyn Fn(Channel) -> bool) {
        let overdue = (desk.shared.compare_every * INTERVALS).max(OVERDUE);
        if self.touched
            && self.checked.elapsed() > overdue
            && self.told.elapsed() > overdue
            && self.lost.is_none()
            && self.held.is_none()
            && self.main.as_ref().is_some_and(|main| !waits(main.channel))
        {
            self.told = Instant::now();
            desk.count(|c| &c.unaudited);
            let nothing = Event::Compared {
                rows: 0,
                differed: 0,
            };
            self.put(desk, nothing);
        }
    }

    /// Compares the recorded screen with the core's, both drawn by the same
    /// emulator from what the core sent.
    fn judge(&mut self, desk: &mut Desk<'_>) {
        let (Some(second), Some(ours)) = (&mut self.second, &mut self.screen) else {
            return;
        };
        let mut theirs = Screen::new(second.size.0, second.size.1);
        theirs.feed(&second.paint);
        theirs.feed(&second.fresh);
        let (our_rows, their_rows) = (ours.rows(), theirs.rows());
        let (rows, mut differed) = compare(&our_rows, &their_rows);
        let full = [ours.is_full_screen(), theirs.is_full_screen()];
        if full[0] != full[1] {
            differed = differed.max(1);
        }
        // A full screen is not wrapped anew: its program draws it.
        let moved =
            |ours: &[String], full: [bool; 2]| full == [false; 2] && is_reflowed(ours, &their_rows);
        let is_moved = self.resized && moved(&our_rows, full);
        // Or its program has painted over other rows than the core's.
        let is_known = desk.core.is_some_and(|core| core.is_heard());
        let mut is_moved = is_moved
            || differed > 0 && full == [false; 2] && is_known && ours.has_shown(&their_rows);
        // With the change of size at another place it may be the same screen. That
        // does not come about by chance, so there is nothing to wait for.
        let is_core = |screen: &mut Screen| {
            let (rows, now) = (screen.rows(), [screen.is_full_screen(), full[1]]);
            now[0] == now[1] && compare(&rows, &their_rows).1 == 0 || moved(&rows, now)
        };
        let is_late = differed > 0 && !is_moved && ours.in_other_order(is_core).is_some();
        if differed > 0 && !is_late && second.differs.is_none() {
            second.differs = Some(Instant::now());
            return;
        }
        is_moved |= is_late;
        let bytes = [&second.paint[..], &second.fresh].concat();
        // What differs later came after the core drew this.
        let drawn = allow(second.asked);
        self.drop_second(desk);
        desk.count(|c| &c.compared);
        let at = desk.at;
        if differed == 0 {
            self.put(desk, Event::Compared { rows, differed });
            self.screen.iter_mut().for_each(Screen::settle);
            self.turned = None;
            self.touched = false;
            self.verified = drawn;
            self.checked = Instant::now();
            return;
        }
        let reason = if is_moved {
            // Rows move differently in the two emulators, or the size stands at a
            // wrong place in the recording; the core's count.
            if !self.put(desk, Event::Compared { rows, differed: 0 }) {
                return;
            }
            PaintReason::Redrawn
        } else {
            desk.count(|c| &c.differed);
            self.count.whole = false;
            let gap = Gap {
                cause: GapCause::Unexplained,
                from: self.verified.min(at),
                to: at,
                lines: None,
            };
            if !(self.put(desk, Event::Compared { rows, differed }) && self.gap(desk, gap)) {
                return;
            }
            PaintReason::AttachedAgain
        };
        if self.put(desk, Event::Paint { reason, bytes }) {
            self.redrawn(theirs, drawn);
        }
    }
}
