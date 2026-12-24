//! The left swipe over the terminal that sends Esc.
//!
//! An Esc nobody wanted interrupts a working agent, so every doubt means no:
//! only a finger, only to the left, far enough, quick, straight, away from
//! the window's edges, and only when it lifts.
use super::track::{Heading, Track};
use super::{Phase, Source, Step};

/// Distance to the left that sends Esc.
const FIRE_DISTANCE: f32 = 64.0;
/// A swipe that takes longer is not one.
const FIRE_WITHIN_MS: u64 = 500;
/// Swipes that start this near a window edge belong to the system.
const EDGE: f32 = 24.0;
/// Movement to the right that means going back; less is a finger that rolls.
const BACK_SLOP: f32 = 4.0;
/// How long a program that reads the mouse waits for its sideways wheel.
const HOLD_MS: u64 = 120;

/// What the terminal under the finger is like.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EscapeContext {
    /// The setting is on and the terminal can take a key now.
    pub enabled: bool,
    /// The program reads the mouse, so sideways motion is also its wheel.
    pub reads_mouse: bool,
    /// Where the gesture started, in points from the window's left edge.
    pub start_x: f32,
    /// The window's width in points.
    pub window_width: f32,
}

/// What to do with a step; anything but `Hint` also hides the 'esc' hint.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EscapeEffect {
    /// Not ours: scroll with this step as usual.
    Pass,
    /// Ours: do nothing with this step.
    Hold,
    /// Not a swipe after all: scroll by this many points, held ones and this step's.
    Flush(f32),
    /// Ours: this much of the way (0 to 1); at 1 a lift sends Esc.
    Hint(f32),
    /// Send one plain Esc.
    Fire,
    /// The swipe is over and nothing is sent.
    Clear,
}

#[derive(Clone, Copy, Debug)]
struct Swipe {
    track: Track,
    reads_mouse: bool,
}

#[derive(Clone, Copy, Debug, Default)]
enum State {
    /// No swipe, or a gesture that is not one.
    #[default]
    Idle,
    Following(Swipe),
    /// Over; what still comes is the finger's coast, which nobody gets.
    Spent,
}

/// Follows one swipe over the terminal.
#[derive(Clone, Debug, Default)]
pub struct EscapeSwipe {
    state: State,
}

impl EscapeSwipe {
    /// Takes one step; of `cx` only `enabled` counts after the first one.
    pub fn step(&mut self, cx: &EscapeContext, s: Step) -> EscapeEffect {
        if s.source != Source::Finger {
            return EscapeEffect::Pass;
        }
        if s.phase == Phase::Started {
            self.state = if cx.enabled && away_from_edges(cx) {
                State::Following(Swipe {
                    track: Track::begin(s),
                    reads_mouse: cx.reads_mouse,
                })
            } else {
                State::Idle
            };
        }
        let mut swipe = match self.state {
            State::Idle => return EscapeEffect::Pass,
            State::Spent => return EscapeEffect::Hold,
            State::Following(swipe) => swipe,
        };
        match s.phase {
            Phase::Moved => swipe.track.moved(s),
            Phase::Ended => swipe.track.ended(s),
            Phase::Started | Phase::Cancelled => {}
        }
        let (state, effect) = swipe.next(cx.enabled, s);
        self.state = state;
        effect
    }

    /// Forgets the swipe under way; the rest of its steps pass.
    pub fn reset(&mut self) {
        self.state = State::Idle;
    }
}

impl Swipe {
    fn next(self, enabled: bool, s: Step) -> (State, EscapeEffect) {
        let over = matches!(s.phase, Phase::Ended | Phase::Cancelled);
        let x = self.track.x;
        match self.track.heading {
            // A touch that stopped a coast has not moved yet: the wheel needs
            // to see that.
            None if over => return (State::Idle, EscapeEffect::Pass),
            None => return (State::Following(self), EscapeEffect::Pass),
            Some(Heading::Right | Heading::Vertical) => {
                return (State::Idle, EscapeEffect::Pass);
            }
            Some(Heading::Left) => {}
        }
        if !enabled || s.phase == Phase::Cancelled {
            return (State::Idle, EscapeEffect::Clear);
        }
        let taken = s.at.since(self.track.began);
        let late = taken.is_none_or(|ms| ms > FIRE_WITHIN_MS);
        let back = self.track.run > BACK_SLOP;
        let far = x <= -FIRE_DISTANCE && self.track.is_sideways();
        if over && far && !late && !back {
            return (State::Spent, EscapeEffect::Fire);
        }
        if self.reads_mouse {
            let waited = taken.is_none_or(|ms| ms >= HOLD_MS);
            return if over || late || back || (waited && !far) {
                (State::Idle, EscapeEffect::Flush(x))
            } else if far {
                (State::Following(self), EscapeEffect::Hint(1.0))
            } else {
                (State::Following(self), EscapeEffect::Hold)
            };
        }
        if over || late {
            (State::Spent, EscapeEffect::Clear)
        } else if back {
            (State::Following(self), EscapeEffect::Hold)
        } else {
            let part = (-x / FIRE_DISTANCE).clamp(0.0, 1.0);
            (State::Following(self), EscapeEffect::Hint(part))
        }
    }
}

/// False for places and widths that are not numbers, too.
fn away_from_edges(cx: &EscapeContext) -> bool {
    cx.window_width.is_finite() && cx.start_x > EDGE && cx.start_x < cx.window_width - EDGE
}
