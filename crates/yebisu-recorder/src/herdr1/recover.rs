//! Joining a recording that an earlier run of the recorder made. All that is
//! left of it are its last rows, masked, so they are compared without blanks
//! and a masked character agrees with any.

use super::{history::Place, row::ink, snapshot::Snapshot};

/// Characters that must agree before a match counts.
const EVIDENCE: usize = 64;
/// Characters compared at most.
const MOST: usize = 4000;
/// Rows at the bottom that the program may have drawn again since.
const REDRAWN: usize = 60;
/// Comparisons one search may take, some tens of milliseconds.
const BUDGET: usize = 50_000_000;

/// Where the recording goes on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Joint {
    pub place: Place,
    /// The recording's end is there in one place only, to its last character.
    pub proven: bool,
}

const TOP: Place = Place { line: 0, skip: 0 };

/// Looks for the end of `rows` in the pane. `brief`: the interruption was so
/// short that a nearly empty pane that is still the same counts as proof.
pub fn join(rows: &[String], snapshot: &Snapshot, brief: bool) -> Joint {
    let mut theirs = Vec::new();
    // Where each line ends in `theirs`.
    let mut ends = Vec::new();
    for line in &snapshot.lines {
        theirs.extend(ink(line.chars()));
        ends.push(theirs.len());
    }
    let mut ours = Vec::new();
    let mut row_ends = vec![0];
    for row in rows {
        ours.extend(ink(row.chars()));
        row_ends.push(ours.len());
    }
    let place = |end: usize| {
        let line = ends.partition_point(|at| *at < end);
        // A line that goes on after the match has grown: it is new as a whole.
        let grown = ends.get(line).is_some_and(|at| *at > end);
        Place {
            line: line + usize::from(!grown),
            skip: 0,
        }
    };
    if ours.len() < EVIDENCE {
        let same = !ours.is_empty() && agree_at_start(&ours, &theirs) && !snapshot.cut;
        return Joint {
            place: if same { place(ours.len()) } else { TOP },
            proven: same && brief,
        };
    }
    let mut budget = BUDGET;
    let mut last = usize::MAX;
    for end in row_ends.iter().rev().take(REDRAWN + 1).copied() {
        if end == last {
            continue;
        }
        if end < EVIDENCE {
            break;
        }
        let whole = last == usize::MAX;
        last = end;
        let wanted = &ours[end.saturating_sub(MOST)..end];
        match places(wanted, &theirs, &mut budget) {
            Some((_, 0)) => {}
            // The first of several keeps the most: rows may be recorded twice,
            // none is left out.
            Some((first, count)) => {
                return Joint {
                    place: place(first),
                    proven: whole && count == 1,
                };
            }
            None => break,
        }
    }
    Joint {
        place: TOP,
        proven: false,
    }
}

fn agree(ours: char, theirs: char) -> bool {
    ours == theirs || matches!(ours, '*' | '＊')
}

fn agree_at_start(ours: &[char], theirs: &[char]) -> bool {
    theirs.len() >= ours.len() && ours.iter().zip(theirs).all(|(a, b)| agree(*a, *b))
}

/// Where `ours` first ends in `theirs`, and in how many places it does (two
/// stand for many). `None` when the search takes too long.
fn places(ours: &[char], theirs: &[char], budget: &mut usize) -> Option<(usize, usize)> {
    let mut found = (0, 0);
    for end in EVIDENCE..=theirs.len() {
        // At the start of what the pane still has, a part is enough.
        let wanted = ours.len().min(end);
        let mut proof = 0;
        let agreed = ours
            .iter()
            .rev()
            .zip(theirs[..end].iter().rev())
            .take(wanted)
            .take_while(|(a, b)| {
                // A masked character agrees with anything and proves nothing.
                proof += usize::from(a == b);
                agree(**a, **b)
            })
            .count();
        *budget = budget.checked_sub(agreed + 1)?;
        if agreed == wanted && proof >= EVIDENCE / 2 {
            found = match found {
                (_, 0) => (end, 1),
                (first, _) => return Some((first, 2)),
            };
        }
    }
    Some(found)
}

#[cfg(test)]
#[path = "recover_tests.rs"]
mod tests;
