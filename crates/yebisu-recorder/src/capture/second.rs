//! A second stream beside the main one, for as long as it takes to see that
//! both say the same. It serves two ends: an observer takes the place of a
//! guest without a byte lost or recorded twice, and the core's own drawing of
//! the screen is compared with the recorded one.

use super::{
    screen::{Screen, compare},
    terminal::{Desk, Stream, Tracked},
};
use crate::core::{
    link::{Channel, Opening, Seat},
    paint::Piece,
    wire::{Attached, Refusal},
};
use std::time::{Duration, Instant};
use yebisu_recall::model::{Event, Gap, GapCause, PaintReason};

/// Output goes to both streams in one step, so after a silence both have the
/// same. A comparison that was too quick is only made again ([`DOUBT`]). A
/// change of streams would record something twice: it takes this much output
/// that is the same on both, or a longer silence.
const SILENCE: Duration = Duration::from_millis(8);
const LONG_SILENCE: Duration = Duration::from_millis(50);
const SAME: usize = 64;
/// Screens have to differ for so long before it counts.
const DOUBT: Duration = Duration::from_millis(500);
/// How long to wait for such a silence.
const PATIENCE: Duration = Duration::from_secs(3);
/// Output kept for the comparison; more than this is no silence.
const MOST: usize = 1 << 20;
/// After an attempt that never found a silence.
const PAUSE: Duration = Duration::from_secs(20);

pub(super) struct Second {
    /// It replaces the main stream; otherwise it is only compared with it.
    replaces: bool,
    since: Instant,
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

    pub fn beside(&mut self, bytes: &[u8]) {
        if self.stream.is_some() {
            self.beside.extend_from_slice(bytes);
        }
    }

    fn is_too_long(&self) -> bool {
        self.beside.len().max(self.fresh.len()) > MOST || self.since.elapsed() > PATIENCE
    }

    /// Both streams have brought the same since the core drew.
    fn agrees(&self) -> bool {
        !self.paint.is_empty() && self.beside.ends_with(&self.fresh)
    }
}

impl Tracked {
    /// Whether its screen has gone uncompared for `every`.
    pub fn is_due(&self, every: Duration) -> bool {
        self.touched && self.checked.elapsed() > every && self.is_steady()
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
        self.open_second(desk, false);
    }

    fn open_second(&mut self, desk: &mut Desk<'_>, replaces: bool) {
        let Some(core) = desk.core else { return };
        let (seat, opening) = if replaces {
            (Seat::Observer, Opening::Replace)
        } else {
            (self.seat(core), Opening::Check)
        };
        if core.attach(&self.address, seat, 0, opening).is_ok() {
            self.second = Some(Second {
                replaces,
                since: Instant::now(),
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
        match (&mut self.second, channel, result) {
            (Some(second), Some(channel), Ok(attached))
                if second.stream.is_none() && size(&attached) == second.size =>
            {
                let stream = Stream::new(channel, false, attached.size_control, desk.at);
                second.stream = Some(stream);
            }
            // It came too late, or in the middle of a change of size.
            (_, channel, _) => {
                if let Some(channel) = channel {
                    desk.leave(channel);
                }
                self.drop_second(desk);
            }
        }
    }

    pub fn drop_second(&mut self, desk: &mut Desk<'_>) {
        if let Some(stream) = self.second.take().and_then(|second| second.stream) {
            desk.leave(stream.channel);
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
    }

    /// It did not come about, and is tried again before long.
    fn put_off(&mut self, desk: &mut Desk<'_>) {
        self.drop_second(desk);
        self.paused = Some(Instant::now() + PAUSE);
    }

    /// Looks whether the two streams agree by now. Everything that has arrived
    /// has been worked through.
    pub fn second_tick(&mut self, desk: &mut Desk<'_>) {
        let guest = self.main.as_ref().is_some_and(|main| main.guest);
        if guest && self.led && self.is_steady() {
            self.open_second(desk, true);
            return;
        }
        let (Some(second), Some(main)) = (&self.second, &self.main) else {
            return;
        };
        let enough = if second.replaces && second.fresh.len() < SAME {
            LONG_SILENCE
        } else {
            SILENCE
        };
        let silent =
            |stream: &Stream| stream.arrived.elapsed() > enough && !stream.detector.holds();
        let quiet = silent(main) && second.stream.as_ref().is_some_and(silent);
        let settled = second.differs.is_none_or(|since| since.elapsed() > DOUBT);
        if quiet && settled && second.agrees() {
            if second.replaces {
                self.hand_over(desk);
            } else {
                self.judge(desk);
            }
        } else if second.is_too_long() {
            self.put_off(desk);
        }
    }

    /// The second stream goes on exactly where the main one stands.
    fn hand_over(&mut self, desk: &mut Desk<'_>) {
        let stream = self.second.take().and_then(|second| second.stream);
        if let (Some(mut stream), Some(main)) = (stream, self.main.take()) {
            desk.leave(main.channel);
            stream.painted = true;
            stream.heard = main.heard;
            self.main = Some(stream);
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
        let (rows, mut differed) = compare(&ours.rows(), &theirs.rows());
        if ours.is_full_screen() != theirs.is_full_screen() {
            differed = differed.max(1);
        }
        if differed > 0 && second.differs.is_none() {
            second.differs = Some(Instant::now());
            return;
        }
        let bytes = [&second.paint[..], &second.fresh].concat();
        self.drop_second(desk);
        desk.count(|c| &c.compared);
        let at = desk.at;
        if differed == 0 {
            self.put(desk, Event::Compared { rows, differed });
            self.touched = false;
            self.verified = at;
            self.checked = Instant::now();
            return;
        }
        let reason = if self.resized {
            // Rows move differently in the two emulators; the core's count.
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
            self.redrawn(theirs, at);
        }
    }
}
