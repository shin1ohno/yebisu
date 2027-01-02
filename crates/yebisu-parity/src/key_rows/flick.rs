//! A touch on the arrow key that the app and the browser demo draw
//! themselves. The rule is herdr-uikit's (`keyboard_bar/arrow.rs`, the owner's
//! decision of 2026-11-29), which draws the key over the software keyboard but
//! builds for iOS only: the finger's place on the key names the arrow, the
//! centre names none, the arrow is sent at the lift, and a held one repeats,
//! faster the farther the finger is from the centre.
//!
//! Sizes and points are the key's own, with the origin at its top left.

use super::catalog;

/// Half the width of the centre that names no arrow, of the key's width.
const DEAD_WIDTH: f32 = 0.2;
/// Half its height, of the key's height.
const DEAD_HEIGHT: f32 = 0.15;
const HOLD_MS: u64 = 500;
const REPEAT_MS: u64 = 100;
/// Between repeats when the finger is beyond the key's edge.
const FAST_REPEAT_MS: u64 = 70;
/// Between repeats when it is a whole key beyond the edge.
const FASTEST_REPEAT_MS: u64 = 40;
/// The distance from the centre, in half-sizes, that repeats fastest.
const FASTEST_REACH: f32 = 3.0;

/// One of the four arrows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrow {
    /// Up.
    Up,
    /// Down.
    Down,
    /// Left.
    Left,
    /// Right.
    Right,
}

impl Arrow {
    /// The item id of the built-in key that sends the arrow.
    pub fn id(self) -> u32 {
        let [up, down, left, right] = catalog::ARROWS;
        catalog::id(match self {
            Self::Up => up,
            Self::Down => down,
            Self::Left => left,
            Self::Right => right,
        })
    }
}

/// What the key's timer does after a touch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Timer {
    /// Leave a pending timer as it is.
    Keep,
    /// Cancel a pending timer.
    Stop,
    /// Fire after this many milliseconds, in place of a pending timer.
    After(u64),
}

/// One touch on the key, from the finger's landing to its lift.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flick {
    arrow: Option<Arrow>,
    /// The timer sent `arrow` already, so the lift sends nothing more.
    repeating: bool,
    interval: u64,
}

/// The finger's offset from the centre, in sizes of the key.
fn offset(size: (f32, f32), point: (f32, f32)) -> Option<(f32, f32)> {
    let (x, y) = (point.0 / size.0 - 0.5, point.1 / size.1 - 0.5);
    (size.0 > 0.0 && size.1 > 0.0 && x.is_finite() && y.is_finite()).then_some((x, y))
}

/// The arrow at `point` of a key of `size`; `None` at the centre. The key's
/// diagonals divide the arrows, so each has a quarter of a wide key too.
pub fn arrow_at(size: (f32, f32), point: (f32, f32)) -> Option<Arrow> {
    let (x, y) = offset(size, point)?;
    if x.abs() < DEAD_WIDTH && y.abs() < DEAD_HEIGHT {
        return None;
    }
    Some(match (x.abs() >= y.abs(), x < 0.0, y < 0.0) {
        (true, true, _) => Arrow::Left,
        (true, false, _) => Arrow::Right,
        (false, _, true) => Arrow::Up,
        (false, _, false) => Arrow::Down,
    })
}

fn interval(size: (f32, f32), point: (f32, f32)) -> u64 {
    let reach = offset(size, point).map_or(0.0, |(x, y)| 2.0 * x.abs().max(y.abs()));
    if reach > FASTEST_REACH {
        FASTEST_REPEAT_MS
    } else if reach > 1.0 {
        FAST_REPEAT_MS
    } else {
        REPEAT_MS
    }
}

impl Flick {
    /// The arrow that the finger names now, to draw.
    pub fn arrow(&self) -> Option<Arrow> {
        self.arrow
    }

    /// The finger landed or moved to `point`. Another arrow starts the hold
    /// over, and the centre ends it.
    pub fn touch(&mut self, size: (f32, f32), point: (f32, f32)) -> Timer {
        let arrow = arrow_at(size, point);
        if arrow != self.arrow {
            *self = Self {
                arrow,
                ..Self::default()
            };
            return arrow.map_or(Timer::Stop, |_| Timer::After(HOLD_MS));
        }
        let interval = interval(size, point);
        if self.repeating && interval != self.interval {
            self.interval = interval;
            return Timer::After(interval);
        }
        Timer::Keep
    }

    /// The timer fired with the finger at `point`: the arrow to send now, and
    /// the next timer.
    pub fn fire(&mut self, size: (f32, f32), point: (f32, f32)) -> (Option<Arrow>, Timer) {
        if self.arrow.is_none() {
            return (None, Timer::Stop);
        }
        self.repeating = true;
        self.interval = interval(size, point);
        (self.arrow, Timer::After(self.interval))
    }

    /// The finger lifted at `point`: the arrow to send, if the timer has not
    /// sent it. The touch and its timer are over.
    pub fn release(&mut self, size: (f32, f32), point: (f32, f32)) -> Option<Arrow> {
        self.touch(size, point);
        let sent = self.repeating;
        std::mem::take(self).arrow.filter(|_| !sent)
    }
}
