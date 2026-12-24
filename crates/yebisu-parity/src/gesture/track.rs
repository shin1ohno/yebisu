//! What the reducers know about the gesture they follow.
use super::{Millis, Source, Step, TOUCH_SLOP};

/// A step longer than this is not a movement: no screen is this wide.
const MAX_STEP: f32 = 4096.0;
/// How far back the speed at the lift looks (GPUI's value).
const SPEED_WINDOW_MS: u64 = 100;
/// A pause longer than this means that the finger stopped (GPUI's value).
const STOPPED_MS: u64 = 40;
/// Samples closer together than this say nothing about speed.
const MIN_SPEED_MS: u64 = 8;
const SAMPLES: usize = 8;

/// The way of a gesture's first clear movement. It fixes the axis until the
/// gesture ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Heading {
    Left,
    Right,
    Vertical,
}

/// The movement in one direction of one step; 0 for a malformed one.
pub(super) fn movement(delta: f32) -> f32 {
    if delta.abs() <= MAX_STEP { delta } else { 0.0 }
}

/// One gesture: its totals, its axis and its latest samples.
#[derive(Clone, Copy, Debug)]
pub(super) struct Track {
    pub(super) source: Source,
    /// When the movement became clear.
    pub(super) began: Millis,
    /// Distance that makes the movement clear.
    slop: f32,
    /// Total movement to the right.
    pub(super) x: f32,
    y: f32,
    /// `None` until the movement is clear.
    pub(super) heading: Option<Heading>,
    /// The latest (time, `x`), newest last; only `known` are real.
    samples: [(Millis, f32); SAMPLES],
    known: usize,
}

impl Track {
    pub(super) fn begin(step: Step) -> Self {
        // GPUI starts a finger's pan past the slop and has locked its axis. But
        // a touch that caught a coast starts with no movement, and then even a
        // roll of one point is a step; a trackpad's steps are always like that.
        let clear =
            step.source == Source::Finger && (movement(step.dx) != 0.0 || movement(step.dy) != 0.0);
        let mut track = Self {
            source: step.source,
            began: step.at,
            slop: if clear { 0.0 } else { TOUCH_SLOP },
            x: 0.0,
            y: 0.0,
            heading: None,
            samples: [(step.at, 0.0); SAMPLES],
            known: 0,
        };
        track.moved(step);
        track
    }

    pub(super) fn moved(&mut self, step: Step) {
        self.add(step);
        self.samples.rotate_left(1);
        if let Some(newest) = self.samples.last_mut() {
            *newest = (step.at, self.x);
        }
        self.known = (self.known + 1).min(SAMPLES);
    }

    /// The lift's step counts in the total, never in the speed.
    pub(super) fn ended(&mut self, step: Step) {
        self.add(step);
    }

    fn add(&mut self, step: Step) {
        self.x += movement(step.dx);
        self.y += movement(step.dy);
        if self.heading.is_none() && self.x.hypot(self.y) > self.slop {
            self.began = step.at;
            self.heading = Some(if self.x.abs() <= self.y.abs() {
                Heading::Vertical
            } else if self.x < 0.0 {
                Heading::Left
            } else {
                Heading::Right
            });
        }
    }

    /// True for a sideways gesture that is still more sideways than vertical.
    pub(super) fn is_sideways(&self) -> bool {
        matches!(self.heading, Some(Heading::Left | Heading::Right)) && self.x.abs() > self.y.abs()
    }

    /// Sideways speed at a lift at `at`, in points per second; 0 when the
    /// finger had stopped or the samples say nothing.
    pub(super) fn speed(&self, at: Millis) -> f32 {
        let mut samples = self.samples.iter().rev().take(self.known);
        let Some(&(newest, end)) = samples.next() else {
            return 0.0;
        };
        if at.since(newest).is_none_or(|rest| rest > STOPPED_MS) {
            return 0.0;
        }
        let (mut oldest, mut start) = (newest, end);
        for &(time, x) in samples {
            let steady = oldest.since(time).is_some_and(|gap| gap <= STOPPED_MS);
            let recent = newest.since(time).is_some_and(|age| age <= SPEED_WINDOW_MS);
            if !(steady && recent) {
                break;
            }
            (oldest, start) = (time, x);
        }
        match newest.since(oldest) {
            // At most SPEED_WINDOW_MS, so the conversion is exact.
            Some(ms) if ms >= MIN_SPEED_MS => (end - start) * 1000.0 / ms as f32,
            _ => 0.0,
        }
    }
}
