//! Finger and trackpad swipes on rows and on the header (docs/parity.md). The
//! decisions are in `yebisu_parity::gesture`; this file feeds it GPUI events.
//!
//! GPUI turns a finger's drag into scroll events and locks them to one axis,
//! so a swipe leaves taps, long presses and the list's own scrolling alone. A
//! surface that takes swipes lies on a [`coast_stop`], or is one:
//!
//! ```ignore
//! let at = self.shell.swipe.clock.now();
//! let effect = rows.step(&key, &actions, width, READS, step_from(event, at));
//! ```
//!
//! A gesture keeps the row it started on: every later step, its momentum too,
//! is delivered where the finger went down.
use gpui::{Div, ScrollDelta, ScrollEvent, ScrollSource, Stateful, TouchPhase, div, prelude::*};
use std::time::Instant;
use yebisu_parity::gesture::{LayoutDirection, Millis, Phase, Source, Step};

#[path = "swipe_motion.rs"]
pub(crate) mod motion;

/// The way yebisu's interface reads: its texts are English only.
pub(crate) const READS: LayoutDirection = LayoutDirection::LeftToRight;

/// Every swipe in progress.
#[derive(Debug, Default)]
pub(crate) struct SwipeState {
    pub(crate) clock: Clock,
    pub(in crate::shell) header: super::header_swipe::HeaderSwipe,
}

/// The one clock of all swipes; a test sets it by hand.
#[derive(Debug)]
pub(crate) struct Clock {
    started: Instant,
    #[cfg(test)]
    pub(crate) set: Option<Millis>,
}

impl Default for Clock {
    fn default() -> Self {
        Self {
            started: Instant::now(),
            #[cfg(test)]
            set: None,
        }
    }
}

impl Clock {
    pub(crate) fn now(&self) -> Millis {
        #[cfg(test)]
        if let Some(at) = self.set {
            return at;
        }
        Millis(u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX))
    }
}

/// One scroll event as the gesture rules read it. A wheel's notch is measured
/// in lines and never swipes.
pub(crate) fn step_from(event: &ScrollEvent, at: Millis) -> Step {
    let (dx, dy, source) = match event.delta {
        ScrollDelta::Lines(lines) => (lines.x, lines.y, Source::Wheel),
        ScrollDelta::Pixels(pixels) => (
            f32::from(pixels.x),
            f32::from(pixels.y),
            match event.source {
                ScrollSource::Touch => Source::Finger,
                ScrollSource::Pointer => Source::Trackpad,
            },
        ),
    };
    let phase = match event.touch_phase {
        TouchPhase::Started => Phase::Started,
        TouchPhase::Moved => Phase::Moved,
        TouchPhase::Ended => Phase::Ended,
        TouchPhase::Cancelled => Phase::Cancelled,
    };
    Step {
        phase,
        dx,
        dy,
        at,
        source,
    }
}

/// An invisible layer that ends the coast of a flick which scrolls nothing.
/// GPUI lets a fling run on for seconds over an element that is no scroll
/// container, and the next tap only stops it. This layer is a container with
/// no room to scroll, which GPUI takes as content at its edge. It must see the
/// momentum: a handler in front that uses a step up stops the event, and then
/// the coast goes on.
pub(crate) fn coast_stop(id: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .absolute()
        .inset_0()
        .overflow_scroll()
        .restrict_scroll_to_axis()
}

#[cfg(test)]
#[path = "swipe_lists_tests.rs"]
mod lists_tests;

#[cfg(test)]
#[path = "swipe_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "swipe_touch.rs"]
pub(crate) mod touch;
