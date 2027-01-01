//! Tells words that are shown again from words that are only drawn again.
//!
//! A command that fails a second time is an event of its own; a transcript that
//! a program clears and draws anew is not. Both put words on the screen that
//! were written before. What tells them apart:
//!
//! - words that were on the screen a moment ago moved, or flickered;
//! - after a clear, rows are counted: as many copies as were written before are
//!   the old text, and one more is new;
//! - otherwise words that were away come back as news. On the alternate screen
//!   a person pages to and fro, so there they must have been away for longer.

use super::{
    credit::Credit,
    past::Past,
    sheet::{Around, Joined, Pairs, Shown},
    stand::Stand,
};
use crate::model::{Moment, Place};
use std::collections::{HashMap, VecDeque};

/// Words that are back after less than this were only drawn again.
pub(super) const FLICKER_MS: u64 = 250;
pub(super) const AWAY_MS: u64 = 10_000;
/// How often the same words come back as news, and the time after which they
/// may once more: a sign that blinks all night is not worth a line each time.
pub(super) const RETURNS: u64 = 32;
pub(super) const RETURN_MS: u64 = 10_000;
/// The lowest row in use counts for this long after it was cleared: a program
/// that draws in two steps leaves its rows empty in between.
const LOWEST_MS: u64 = 1_000;
/// Rows that are counted after one clear, and rows that just left.
pub(super) const COUNTED: usize = 1 << 16;
pub(super) const LEFT: usize = 4096;

/// A look, as far as this module needs it.
pub(super) struct Look<'a> {
    pub old: &'a [Shown],
    pub pairs: &'a Pairs,
    /// Until when the old rows stood, when the new ones came, and now.
    pub looked: Moment,
    pub last: Place,
    pub now: Moment,
    pub alternate: bool,
    /// Before these rows came, the program was drawing its text again.
    pub redraw: bool,
    /// Not the program but the core or the recorder drew it.
    pub painted: bool,
    /// The first new row behind each clear.
    pub clears: &'a [usize],
    /// Rows that scrolled off the top before the first one here.
    pub scrolled: u64,
}

pub(super) struct News {
    /// The words of rows that just left the screen, and when.
    left: VecDeque<(Moment, u64)>,
    /// Rows drawn since the last clear and between the two before it, by words.
    frame: HashMap<u64, u32>,
    frame_before: HashMap<u64, u32>,
    returns: Credit,
    /// The lowest row in use, counted from the first one ever, and when.
    lowest: (u64, Moment),
}

impl News {
    pub fn new() -> Self {
        Self {
            left: VecDeque::new(),
            frame: HashMap::new(),
            frame_before: HashMap::new(),
            returns: Credit::new(RETURNS, RETURN_MS),
            lowest: (0, Moment(0)),
        }
    }

    /// Marks the new rows that are news although their words were written.
    pub fn judge(&mut self, look: &Look<'_>, past: &mut Past, new: &mut [Shown]) {
        self.leave(look);
        let appended = self.appended(look, new);
        let mut in_frame = look.redraw;
        let mut is_cleared = false;
        if !look.redraw {
            self.frame.clear();
            self.frame_before.clear();
        }
        let mut clears = look.clears.iter().peekable();
        let mut old_text: Option<Joined> = None;
        // A drawing of the core is of a taller screen at times: what stands above
        // the rows that were there scrolled away long ago, and did not come back.
        let kept = look.pairs.old_of.iter().zip(&*new);
        let kept = kept
            .skip(1)
            .position(|(old, new)| old.is_some() && !new.row.is_blank());
        let drawn = if look.painted {
            kept.map_or(new.len(), |at| at + 1)
        } else {
            0
        };
        for at in 1..new.len() {
            while clears.next_if(|clear| **clear <= at).is_some() {
                if !self.frame.is_empty() {
                    self.frame_before = std::mem::take(&mut self.frame);
                }
                (in_frame, is_cleared) = (true, true);
            }
            let Shown { row, counted, .. } = &new[at];
            if row.is_blank() || new[at].spare {
                continue;
            }
            let fresh = look.pairs.old_of[at].is_none();
            let words = row.words;
            if in_frame && !look.alternate {
                // A row above the clear belongs to the drawing before, and counts
                // once there. It would be news at the wrong place otherwise.
                if !counted || is_cleared {
                    self.count(look, past, &mut new[at], fresh && at > drawn);
                }
            } else if !fresh || self.came_back(words) {
                // It stayed, moved or flickered.
            } else if look.alternate {
                let away = past
                    .seen(words)
                    .is_some_and(|seen| look.now.since(seen) >= AWAY_MS);
                if away && !stands(look, new, words) && self.returns.spend(words, look.now) {
                    new[at].news = true;
                    past.saw(words, look.now);
                }
            } else {
                // What scrolled away before a clear was added below as well.
                let appended = appended || clears.peek().is_some();
                if !appended && past.times(words) == 0 {
                    continue;
                }
                let rewrapped = past.may_find(&row.folded)
                    && old_text
                        .get_or_insert_with(|| Joined::new(look.old))
                        .places(&Around::new(new, at, false))
                        .any(|mut rows| rows.any(|old| look.pairs.new_of[old].is_none()));
                new[at].news = !rewrapped && (appended || self.returns.spend(words, look.now));
            }
        }
    }

    /// Counts a row that was drawn after a clear.
    fn count(&mut self, look: &Look<'_>, past: &Past, row: &mut Shown, fresh: bool) {
        let words = row.row.words;
        row.counted = true;
        if self.frame.len() >= COUNTED {
            return;
        }
        let count = self.frame.entry(words).or_default();
        *count += 1;
        let count = *count;
        let known = past.times(words);
        if row.news && !row.written {
            return;
        }
        let more = count > known.max(1);
        // In a program that keeps clearing the screen, words can also come
        // back that the frame before did not have.
        let back = || {
            let before = self.frame_before.get(&words).copied().unwrap_or(0);
            fresh && known > 0 && !self.frame_before.is_empty() && before < count
        };
        let news =
            more || (back() && !self.came_back(words) && self.returns.spend(words, look.now));
        if news {
            *row = Shown {
                news: true,
                counted: true,
                stand: Stand::new(&row.row.folded, look.looked),
                ..Shown::new(row.row.clone(), look.last, look.looked)
            };
        }
    }

    /// Notes the rows that left the screen.
    fn leave(&mut self, look: &Look<'_>) {
        while self
            .left
            .front()
            .is_some_and(|(at, _)| look.now.since(*at) > FLICKER_MS)
        {
            self.left.pop_front();
        }
        for (row, heir) in look.old.iter().zip(&look.pairs.new_of).skip(1) {
            if heir.is_none() && !row.row.is_blank() && !row.spare {
                if self.left.len() >= LEFT {
                    self.left.pop_front();
                }
                self.left.push_back((look.looked, row.row.words));
            }
        }
    }

    /// Whether these words left just now; each row comes back once.
    fn came_back(&mut self, words: u64) -> bool {
        let at = self.left.iter().position(|(_, left)| *left == words);
        at.and_then(|at| self.left.remove(at)).is_some()
    }

    /// Whether the program added rows below all others: they are news even if
    /// they say what was said before.
    fn appended(&mut self, look: &Look<'_>, new: &[Shown]) -> bool {
        let bottom = |rows: &[Shown]| {
            let last = rows.iter().rposition(|shown| !shown.row.is_blank());
            look.scrolled + last.unwrap_or(0) as u64
        };
        let (before, after) = (bottom(look.old), bottom(new));
        let lowest = match self.lowest {
            (lowest, seen) if look.looked.since(seen) <= LOWEST_MS => lowest.max(before),
            _ => before,
        };
        let redraw = look.redraw || !look.clears.is_empty();
        if redraw || after >= lowest || look.now.since(self.lowest.1) > LOWEST_MS {
            self.lowest = (after, look.now);
        }
        !redraw && !look.alternate && after > lowest
    }

    /// Rows that are remembered.
    #[cfg(test)]
    pub fn size(&self) -> usize {
        self.left.len() + self.frame.len() + self.frame_before.len() + self.returns.kinds()
    }
}

/// Whether another row with these words stood and stays.
fn stands(look: &Look<'_>, new: &[Shown], words: u64) -> bool {
    new.iter()
        .zip(&look.pairs.old_of)
        .any(|(shown, from)| from.is_some() && shown.row.words == words)
}
