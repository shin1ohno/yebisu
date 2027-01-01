//! A moment of a recording under a finger. The track shows the whole
//! recording, so one point can be half a minute; a finger that moves away
//! from the track, up or down, drags finer. No GPUI in here.
use yebisu_recall::model::Moment;

/// Up to this far from the track's middle the time follows the finger.
pub(crate) const FULL_WITHIN: f32 = 44.;
/// Every further step of this length halves the speed.
const HALVES_EVERY: f32 = 30.;
/// The finest drag.
const FINEST: f32 = 1. / 64.;

/// A stretch of time drawn from the left edge to the right one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Track {
    pub(crate) from: Moment,
    pub(crate) to: Moment,
}

impl Track {
    /// Never empty, so that every position has one moment.
    pub(crate) fn new(from: Moment, to: Moment) -> Self {
        Self {
            from,
            to: to.max(from.plus(1)),
        }
    }

    fn ms(self) -> f64 {
        self.to.since(self.from) as f64
    }

    /// Where `at` is, from 0 at the left to 1 at the right.
    pub(crate) fn fraction(self, at: Moment) -> f32 {
        (at.since(self.from) as f64 / self.ms()).clamp(0., 1.) as f32
    }

    /// The moment at `fraction` of the width.
    pub(crate) fn moment(self, fraction: f32) -> Moment {
        let fraction = if fraction.is_finite() {
            f64::from(fraction.clamp(0., 1.))
        } else {
            0.
        };
        self.from.plus((fraction * self.ms()).round() as u64)
    }

    pub(crate) fn clamp(self, at: Moment) -> Moment {
        at.clamp(self.from, self.to)
    }
}

/// How much of the finger's way the time follows, `away` points from the
/// track's middle.
pub(crate) fn speed(away: f32) -> f32 {
    let beyond = (away.abs() - FULL_WITHIN).max(0.);
    0.5_f32.powf(beyond / HALVES_EVERY).max(FINEST)
}

/// The track's place on the screen, as far as a drag needs it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Rail {
    pub(crate) left: f32,
    pub(crate) width: f32,
    /// The height of the track's middle.
    pub(crate) middle: f32,
}

/// A finger or a pressed pointer on the track.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Drag {
    /// What was shown before, for a drag that the system cancels.
    pub(crate) before: Moment,
    /// Milliseconds from the track's start: fine drags add parts of one.
    offset: f64,
    x: f32,
    /// How fine the last move was, 1 on the track.
    pub(crate) speed: f32,
}

impl Drag {
    /// The time jumps to the point touched.
    pub(crate) fn start(track: Track, rail: Rail, x: f32, before: Moment) -> Self {
        let at = track.moment((x - rail.left) / rail.width.max(1.));
        Self {
            before,
            offset: at.since(track.from) as f64,
            x,
            speed: 1.,
        }
    }

    /// Moves the time as far as the finger went, less the farther away it is.
    pub(crate) fn follow(&mut self, track: Track, rail: Rail, x: f32, y: f32) -> Moment {
        let way = f64::from(x - self.x) / f64::from(rail.width.max(1.)) * track.ms();
        self.x = x;
        self.speed = speed(y - rail.middle);
        self.offset = (self.offset + way * f64::from(self.speed)).clamp(0., track.ms());
        self.at(track)
    }

    pub(crate) fn at(&self, track: Track) -> Moment {
        track.clamp(track.from.plus(self.offset.round() as u64))
    }

    /// `1/8 speed` while the drag is finer than the finger.
    pub(crate) fn hint(&self) -> Option<String> {
        (self.speed < 0.75).then(|| format!("1/{} speed", (1. / self.speed).round() as u32))
    }
}

/// The highest bar of `buckets` that falls into each of `columns` columns, as
/// a share of the busiest. Loud and quiet stretches differ by a thousand
/// times, so the share is one of the logarithms; anything at all is seen.
pub(crate) fn bars(buckets: &[u32], columns: usize) -> Vec<f32> {
    let loudest = buckets.iter().copied().max().unwrap_or(0);
    if loudest == 0 || columns == 0 {
        return vec![0.; columns];
    }
    let whole = f64::from(loudest).ln_1p();
    (0..columns)
        .map(|column| {
            let start = column * buckets.len() / columns;
            let end = ((column + 1) * buckets.len())
                .div_ceil(columns)
                .clamp(start + 1, buckets.len().max(start + 1));
            let most = buckets
                .get(start..end)
                .and_then(|part| part.iter().copied().max())
                .unwrap_or(0);
            if most == 0 {
                0.
            } else {
                ((f64::from(most).ln_1p() / whole) as f32).max(0.08)
            }
        })
        .collect()
}

#[cfg(test)]
#[path = "scrub_tests.rs"]
mod tests;
