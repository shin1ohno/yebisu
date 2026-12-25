//! Losses that follow each other are one stretch: a window that a log runs
//! through all day would else be four gaps a second.

use yebisu_recall::model::{Gap, GapCause, Moment};

/// A stretch that goes on is said again this often. A crash of the recorder
/// costs the word on at most this much of it.
const AGAIN: u64 = 10_000;
/// Looks without a loss that do not end a stretch.
const REST: u64 = 2_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stretch {
    /// Up to here it is in the recording.
    said: Moment,
    /// Up to here something may be missing.
    to: Moment,
}

impl Stretch {
    /// From when on it was not said yet.
    pub fn unsaid(&self) -> Option<Moment> {
        (self.to > self.said).then_some(self.said)
    }
}

/// A loss of unknown size.
pub fn gap(cause: GapCause, from: Moment, to: Moment) -> Gap {
    Gap {
        cause,
        from: from.min(to),
        to,
        lines: None,
    }
}

/// Takes in what one look found, and says what has to be recorded now.
pub fn follow(open: &mut Option<Stretch>, lost: Option<(Moment, Moment)>, at: Moment) -> Vec<Gap> {
    let mut gaps = Vec::new();
    let Some((from, to)) = lost else {
        if open.is_some_and(|stretch| at.since(stretch.to) >= REST) {
            gaps.extend(end(open));
        }
        return gaps;
    };
    match open {
        Some(stretch) if from.since(stretch.to) < REST => {
            // It may reach further back than the ones before.
            let from = stretch.said.min(from);
            stretch.to = stretch.to.max(to);
            if stretch.to.since(stretch.said) >= AGAIN {
                gaps.push(gap(GapCause::FellBehind, from, stretch.to));
                stretch.said = stretch.to;
            }
        }
        _ => {
            gaps.extend(end(open));
            gaps.push(gap(GapCause::FellBehind, from, to));
            *open = Some(Stretch { said: to, to });
        }
    }
    gaps
}

/// The part of a stretch that was not said yet.
pub fn end(open: &mut Option<Stretch>) -> Option<Gap> {
    let stretch = open.take()?;
    let from = stretch.unsaid()?;
    Some(gap(GapCause::FellBehind, from, stretch.to))
}

#[cfg(test)]
#[path = "stretch_tests.rs"]
mod tests;
