//! Swipes on rows, on the pane header and over the terminal.
//!
//! The platform turns touches into scroll steps ([`Step`]): GPUI does it in
//! the app, [`Recognizer`] in the browser. Each reducer follows one gesture
//! from `Started` to `Ended` or `Cancelled` and ignores every other step, so
//! the momentum that GPUI sends after a finger's lift does nothing.
//!
//! Positions are points, `x` grows to the right, and time comes in as
//! [`Millis`] from one clock. A delta that is not a movement (NaN, infinite,
//! longer than any screen) counts as zero.
mod escape;
mod page;
mod recognizer;
mod row;
mod settle;
mod track;

pub use escape::{EscapeContext, EscapeEffect, EscapeSwipe};
pub use page::{PageSwipe, PageTurn};
pub use recognizer::{Recognized, Recognizer};
pub use row::{ActionSpec, RowActions, RowEffect, RowSwipe, Side};
pub use settle::settle;

/// Distance that a touch may move and still be a tap (GPUI's `touch_slop`).
pub const TOUCH_SLOP: f32 = 8.0;
/// Time at rest that makes a touch a long press (GPUI's value).
pub const LONG_PRESS_MS: u64 = 500;

/// A time in milliseconds from any fixed start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Millis(pub u64);

impl Millis {
    /// The time since `earlier`, or `None` when the clock went back.
    pub fn since(self, earlier: Self) -> Option<u64> {
        self.0.checked_sub(earlier.0)
    }
}

/// Where a gesture is in its life.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// The first step; it carries movement unless the touch caught a coast.
    Started,
    /// More movement.
    Moved,
    /// The finger lifted, or a trackpad's coast stopped.
    Ended,
    /// The system took the gesture away.
    Cancelled,
}

/// What made a step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// A finger on the screen.
    Finger,
    /// Two fingers on a trackpad; `Ended` comes only after the coast.
    Trackpad,
    /// A wheel's notch, which never swipes.
    Wheel,
}

/// One step of a scroll gesture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    /// Where the gesture is in its life.
    pub phase: Phase,
    /// Movement to the right since the step before, in points.
    pub dx: f32,
    /// Movement down since the step before, in points.
    pub dy: f32,
    /// When it happened.
    pub at: Millis,
    /// What made it.
    pub source: Source,
}

/// The way the interface reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LayoutDirection {
    /// English and Japanese.
    #[default]
    LeftToRight,
    /// Arabic and Hebrew.
    RightToLeft,
}

impl LayoutDirection {
    /// The side whose actions a row at `offset` shows; `None` at rest.
    pub fn side(self, offset: f32) -> Option<Side> {
        if offset > 0.0 {
            Some(match self {
                Self::LeftToRight => Side::Leading,
                Self::RightToLeft => Side::Trailing,
            })
        } else if offset < 0.0 {
            Some(match self {
                Self::LeftToRight => Side::Trailing,
                Self::RightToLeft => Side::Leading,
            })
        } else {
            None
        }
    }

    /// 1 when a row moves right to show `side`, -1 when it moves left.
    fn sign(self, side: Side) -> f32 {
        if self.side(1.0) == Some(side) {
            1.0
        } else {
            -1.0
        }
    }
}
