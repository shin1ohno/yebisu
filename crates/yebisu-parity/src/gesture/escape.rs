//! The left swipe over the terminal that sends Esc.
//!
//! An Esc nobody wanted interrupts a working agent, so every doubt means no:
//! only a finger, only to the left, far enough, quick, straight, away from
//! the window's edges, and only when it lifts.
use super::track::{Heading, Track, movement};
use super::{Millis, Phase, Source, Step};

/// Distance to the left that sends Esc.
const FIRE_DISTANCE: f32 = 64.0;
/// A swipe that takes longer is not one.
const FIRE_WITHIN_MS: u64 = 500;
/// Swipes that start this near a window edge belong to the system.
const EDGE: f32 = 24.0;
/// Movement the other way that means a change of mind; less is a finger that
/// rolls or shakes.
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
    /// Not a swipe after all: scroll by this many points, held ones and this
    /// step's; the wheel has seen no movement of this pan yet.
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
    /// The finger is on its way back to the right.
    back: bool,
    /// The furthest that it got in the way it goes now.
    furthest: f32,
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
                State::Following(Swipe::begin(cx.reads_mouse, s))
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
            Phase::Moved => swipe.moved(s),
            Phase::Ended => swipe.track.ended(s),
            Phase::Started | Phase::Cancelled => {}
        }
        let (state, effect) = swipe.next(cx.enabled, s);
        self.state = state;
        effect
    }

    /// When to call [`Self::tick`] if no step comes first; `None` for never.
    // A finger at rest makes no steps, but its hint and what is held for the
    // program must not wait for it.
    pub fn deadline(&self) -> Option<Millis> {
        match self.state {
            State::Following(swipe) if swipe.is_left() => {
                Some(Millis(swipe.track.began.0.saturating_add(swipe.limit())))
            }
            _ => None,
        }
    }

    /// Takes the time while the finger rests; `None` when nothing changes.
    pub fn tick(&mut self, now: Millis) -> Option<EscapeEffect> {
        let State::Following(swipe) = self.state else {
            return None;
        };
        if !swipe.is_left() || !swipe.is_late(now) {
            return None;
        }
        let (state, effect) = swipe.give_up();
        self.state = state;
        Some(effect)
    }

    /// Forgets the swipe under way; the rest of its steps pass.
    pub fn reset(&mut self) {
        // After a swipe that is over only its coast still comes, and that stays
        // held until the next touch.
        if !matches!(self.state, State::Spent) {
            self.state = State::Idle;
        }
    }
}

impl Swipe {
    fn begin(reads_mouse: bool, s: Step) -> Self {
        let track = Track::begin(s);
        Self {
            track,
            reads_mouse,
            back: false,
            furthest: track.x.min(0.0),
        }
    }

    /// The lift's own step does not come here: GPUI takes back its prediction
    /// in it, which is not the finger going back.
    fn moved(&mut self, s: Step) {
        self.track.moved(s);
        let x = self.track.x;
        let turned = if self.back {
            self.furthest - x
        } else {
            x - self.furthest
        };
        if turned > BACK_SLOP {
            self.back = !self.back;
        }
        if turned > BACK_SLOP || turned < 0.0 {
            self.furthest = x;
        }
    }

    fn next(self, enabled: bool, s: Step) -> (State, EscapeEffect) {
        let over = matches!(s.phase, Phase::Ended | Phase::Cancelled);
        let dropped = !enabled || s.phase == Phase::Cancelled;
        let x = self.track.x;
        if !self.is_left() {
            // Before the way is clear, the wheel sees that the touch stopped a
            // coast, but the first few points wait: they may become a swipe.
            let dx = movement(s.dx);
            let held = self.reads_mouse && x != dx;
            return if self.track.heading.is_none() && !over && !dropped {
                let effect = if self.reads_mouse && dx != 0.0 {
                    EscapeEffect::Hold
                } else {
                    EscapeEffect::Pass
                };
                (State::Following(self), effect)
            } else if held && !dropped {
                (State::Idle, EscapeEffect::Flush(x))
            } else {
                (State::Idle, EscapeEffect::Pass)
            };
        }
        if dropped {
            return (State::Idle, EscapeEffect::Clear);
        }
        let late = self.is_late(s.at);
        if over && self.is_far() && !late && !self.back {
            return (State::Spent, EscapeEffect::Fire);
        }
        if over || late || (self.back && self.reads_mouse) {
            return self.give_up();
        }
        let effect = if self.back || !self.track.is_sideways() {
            EscapeEffect::Hold
        } else if !self.reads_mouse {
            EscapeEffect::Hint((-x / FIRE_DISTANCE).clamp(0.0, 1.0))
        } else if self.is_far() {
            EscapeEffect::Hint(1.0)
        } else {
            EscapeEffect::Hold
        };
        (State::Following(self), effect)
    }

    /// The end of a swipe that sends nothing.
    fn give_up(self) -> (State, EscapeEffect) {
        if self.reads_mouse {
            (State::Idle, EscapeEffect::Flush(self.track.x))
        } else {
            (State::Spent, EscapeEffect::Clear)
        }
    }

    fn is_left(&self) -> bool {
        self.track.heading == Some(Heading::Left)
    }

    fn is_far(&self) -> bool {
        self.track.x <= -FIRE_DISTANCE && self.track.is_sideways()
    }

    /// The time after which the swipe is over without a lift.
    fn limit(&self) -> u64 {
        if self.reads_mouse && !self.is_far() {
            HOLD_MS
        } else {
            FIRE_WITHIN_MS + 1
        }
    }

    /// True as well when the clock went back.
    fn is_late(&self, now: Millis) -> bool {
        now.since(self.track.began)
            .is_none_or(|ms| ms >= self.limit())
    }
}

/// False for places and widths that are not numbers, too.
fn away_from_edges(cx: &EscapeContext) -> bool {
    cx.window_width.is_finite() && cx.start_x > EDGE && cx.start_x < cx.window_width - EDGE
}
