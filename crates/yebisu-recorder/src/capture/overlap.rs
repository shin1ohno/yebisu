//! Joins what the core still has to what was recorded last: rows recorded
//! before are not recorded twice, and everything after them is new.
//!
//! This shows which scrolled rows are there. It does not show that nothing is
//! missing: what a program drew and wiped meanwhile is in no history, and a core
//! that restarted under load has a hole in its own. Only a screen that is still
//! the same, of a terminal nobody has written to, is a proof ([`Overlap::same`]
//! and [`crate::core::tty`]).
//!
//! Texts are compared without blanks and line ends, so wraps, tabs and a
//! changed width do not matter. A text that occurs twice joins nothing for
//! certain: of a thousand equal lines nobody can say how many are missing.

/// Characters that must agree before a match counts.
pub(super) const EVIDENCE: usize = 64;
/// Character comparisons one search may take, some tens of milliseconds.
const BUDGET: usize = 30_000_000;
/// Rows at the bottom that a program may have redrawn: a prompt, a spinner.
const REDRAWN: usize = 60;

/// Rows of characters without blanks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Text {
    chars: Vec<char>,
    /// Where each row ends in `chars`.
    ends: Vec<usize>,
}

impl Text {
    pub fn push(&mut self, c: char) {
        if !c.is_whitespace() && !c.is_control() {
            self.chars.push(c);
        }
    }

    pub fn end_row(&mut self) {
        self.ends.push(self.chars.len());
    }

    pub fn row(&mut self, row: &str) {
        row.chars().for_each(|c| self.push(c));
        self.end_row();
    }

    pub fn rows(&self) -> usize {
        self.ends.len()
    }

    /// The characters of all rows, one after the other.
    pub fn joined(&self) -> String {
        self.chars.iter().collect()
    }

    /// The last row that shows something.
    pub fn last_row(&self) -> usize {
        self.ends.partition_point(|end| *end < self.chars.len())
    }
}

/// The last rows recorded before an interruption.
#[derive(Debug, Clone, Default)]
pub(crate) struct Tail {
    pub text: Text,
    /// The row at which the screen starts; rows above it may have been treated
    /// differently by the core.
    pub screen: usize,
    /// Line feeds between the last text and the cursor.
    pub below: usize,
    /// It was read back from a recording: masked characters agree with any.
    pub masked: bool,
}

/// How far what the core has agrees with what was recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Overlap {
    /// Rows of the core's text that were recorded before.
    pub known: usize,
    /// The row where what was recorded ends; more may follow in it.
    pub last: usize,
    /// All that was recorded last is there, enough of it and in one place, and
    /// nothing follows: the core shows what it showed then.
    pub same: bool,
}

const NOTHING: Overlap = Overlap {
    known: 0,
    last: 0,
    same: false,
};

impl Tail {
    /// Looks for the tail in `theirs`.
    pub fn find(&self, theirs: &Text) -> Overlap {
        let ours = &self.text;
        let mut budget = BUDGET;
        if ours.chars.len() < EVIDENCE {
            return self.short(theirs);
        }
        let above = match self.screen {
            0 => 0,
            row => ours.ends.get(row - 1).copied().unwrap_or(0),
        };
        let last = ours.last_row();
        let mut length = usize::MAX;
        for dropped in 0..=REDRAWN.min(last) {
            let end = ours.ends[last - dropped];
            if end == length {
                continue;
            }
            length = end;
            if end < EVIDENCE {
                break;
            }
            let needed = end.saturating_sub(above).clamp(EVIDENCE.min(end), end);
            let found = self.places(&ours.chars[..end], &theirs.chars, needed, &mut budget);
            match found {
                Places::None => {}
                Places::One { end: at, whole } => {
                    let same = whole && dropped == 0 && at == theirs.chars.len();
                    return theirs.overlap(at, same);
                }
                // The first place keeps the most: rows may be recorded twice,
                // none is left out.
                Places::Many(at) => return theirs.overlap(at, false),
                Places::Unknown => return NOTHING,
            }
        }
        NOTHING
    }

    /// Too little text to be found anywhere but at the very start, where it
    /// joins the two and proves nothing. A blank screen says nothing at all.
    fn short(&self, theirs: &Text) -> Overlap {
        let ours = &self.text.chars;
        let starts = theirs.chars.len() >= ours.len()
            && ours
                .iter()
                .zip(&theirs.chars)
                .all(|(ours, theirs)| self.agree(*ours, *theirs));
        if starts {
            theirs.overlap(ours.len(), false)
        } else {
            NOTHING
        }
    }

    fn agree(&self, ours: char, theirs: char) -> bool {
        ours == theirs || (self.masked && matches!(ours, '*' | '＊'))
    }

    /// Where `ours` ends in `theirs`: its last `needed` characters agree, or
    /// all there are before the start of `theirs` if they are enough.
    fn places(&self, ours: &[char], theirs: &[char], needed: usize, budget: &mut usize) -> Places {
        let mut found = Places::None;
        for end in EVIDENCE.min(needed)..=theirs.len() {
            let wanted = needed.min(end);
            let mut proof = 0;
            let agreed = ours
                .iter()
                .rev()
                .zip(theirs[..end].iter().rev())
                .take(wanted)
                .take_while(|(ours, theirs)| {
                    proof += usize::from(ours == theirs);
                    self.agree(**ours, **theirs)
                })
                .count();
            let Some(left) = budget.checked_sub(agreed + 1) else {
                return Places::Unknown;
            };
            *budget = left;
            // Masked characters agree with anything and count for nothing.
            if agreed == wanted && proof >= EVIDENCE.min(needed) / 2 {
                found = match found {
                    Places::None => Places::One {
                        end,
                        whole: wanted == needed && proof >= EVIDENCE,
                    },
                    Places::One { end: at, .. } => return Places::Many(at),
                    other => return other,
                };
            }
        }
        found
    }
}

enum Places {
    None,
    /// `whole`: all of what was looked for, and enough of it not masked.
    One {
        end: usize,
        whole: bool,
    },
    Many(usize),
    /// The search was given up.
    Unknown,
}

impl Text {
    /// What was recorded ends after `at` characters. A row that goes on is not
    /// known: the line has grown.
    fn overlap(&self, at: usize, same: bool) -> Overlap {
        let last = self.ends.partition_point(|end| *end < at);
        let whole = at > 0 && self.ends.get(last) == Some(&at);
        Overlap {
            known: last + usize::from(whole),
            last,
            same,
        }
    }
}

#[cfg(test)]
#[path = "overlap_tests.rs"]
mod tests;
