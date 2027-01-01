//! What each row of the screen shows, found out in one walk over its cells and
//! kept until the row changes. Every rule asks for the same rows again and
//! again; a screen of 200x120 is half a megabyte of cells.

use super::page::{self, NOWHERE, Run, mix};
use alacritty_terminal::{
    grid::Grid,
    index::Line,
    term::cell::{Cell, Flags},
};
use std::hash::{BuildHasher, RandomState};
use yebisu_recall::tap::{self, Mark, Marks};

/// ASCII that means nothing here but itself.
fn is_plain(character: char) -> bool {
    matches!(character, ' '..='~') && !matches!(character, '#' | '|')
}

/// One row.
#[derive(Default)]
#[cfg_attr(test, derive(Debug, PartialEq))]
pub(super) struct Sight {
    /// What was looked at, and whether blanks at the end counted.
    of: Option<(Mark, bool)>,
    /// What tells the row apart from any other one, and the youngest byte in it.
    /// `None` for a row that nothing is printed on.
    pub fingerprint: Option<(u64, u64)>,
    /// The youngest byte, blanks at the end not counted.
    pub newest_ink: Option<u64>,
    /// The terminal broke the line here.
    pub wraps: bool,
    /// Nothing is to be seen on it.
    pub is_empty: bool,
    /// It could be the middle of a value that a program broke itself.
    pub is_dense: bool,
    /// Has block characters, which can be a QR code.
    pub blocks: bool,
    /// Has a bar, whose meaning the rows around it tell; or any frame.
    pub has_bar: bool,
    pub is_framed: bool,
    pub text: String,
    /// With places in `text`, and the emulator's offsets.
    pub runs: Vec<Run>,
    /// The first byte that drew it, and one after the last.
    pub bounds: Option<(u64, u64)>,
    /// Of the text.
    pub hash: u64,
}

/// All rows of a screen, by the places of their marks.
#[derive(Default)]
pub(super) struct Sights {
    rows: Vec<Sight>,
    keys: RandomState,
}

impl Sights {
    /// The row at `line`. With `blanks`, printed ones at its end count.
    pub fn at(&mut self, line: i32, grid: &Grid<Cell>, marks: &Marks, blanks: bool) -> &Sight {
        let mark = marks.of(line);
        let place = mark.map_or(0, |mark| mark.place);
        if self.rows.len() <= place {
            self.rows.resize_with(place + 1, Sight::default);
        }
        let row = &mut self.rows[place];
        let of = mark.map(|mark| (mark, blanks));
        if row.of != of || of.is_none() {
            let printed = marks.printed(line);
            row.look(&grid[Line(line)][..], printed, blanks);
            row.hash = self.keys.hash_one(row.text.as_str());
            row.of = of;
        }
        #[cfg(all(test, debug_assertions))]
        row.check(&grid[Line(line)][..], blanks, line);
        row
    }
}

impl Sight {
    /// Looks at the cells anew. Nothing was printed from the column `printed` on.
    pub(super) fn look(&mut self, cells: &[Cell], printed: usize, blanks: bool) {
        self.text.clear();
        self.runs.clear();
        // The cell that says it is the last one of the whole row. One that said it
        // before can stand at the end of what is printed.
        self.wraps = page::wraps(cells);
        let cells = cells.get(..printed).unwrap_or(cells);
        let ink = cells.iter().rposition(|cell| !page::is_blank(cell));
        self.is_empty = ink.is_none();
        let ink = if self.wraps {
            cells.len()
        } else {
            ink.map_or(0, |at| at + 1)
        };
        let printed = || {
            let mut rest = cells[ink..].iter();
            rest.rposition(|cell| tap::origin(cell).is_some())
        };
        let end = match blanks.then(printed).flatten() {
            Some(at) => ink + at + 1,
            None => ink,
        };
        let (mut hash, mut next, mut newest) = (1, NOWHERE, None);
        // The origin that goes on from the last character of the text.
        let mut goes_on = None;
        let (mut oldest, mut last) = (NOWHERE, 0);
        // Blocks, and those that are no frames.
        let (mut blocks, mut inner, mut hidden) = (0, 0, false);
        self.text.reserve(end);
        self.newest_ink = None;
        self.has_bar = false;
        self.is_framed = false;
        let mut at = 0;
        while let Some(cell) = cells[..end].get(at) {
            if at == ink {
                self.newest_ink = newest;
            }
            at += 1;
            if page::is_spacer(cell) {
                continue;
            }
            let length = cell.c.len_utf8() as u64;
            let origin = tap::origin(cell).unwrap_or(NOWHERE);
            if origin == NOWHERE {
                // The run ends here. Without its length the row would look
                // judged when it grows up to text that stands further right.
                if next != NOWHERE {
                    hash = mix(hash, next);
                    next = NOWHERE;
                }
            } else {
                if origin != next {
                    hash = mix(mix(hash, next), origin);
                }
                newest = newest.max(Some(origin));
                next = origin + length;
            }
            if page::is_invisible(cell.c) {
                hidden = true;
                continue;
            }
            if goes_on != Some(origin) {
                self.runs.push(Run {
                    at: self.text.len(),
                    origin,
                });
                oldest = oldest.min(origin);
            }
            if origin == NOWHERE {
                goes_on = Some(NOWHERE);
            } else {
                last = last.max(origin + length);
                goes_on = Some(origin + length);
            }
            let character = if cell.c == '\t' { ' ' } else { cell.c };
            self.text.push(character);
            if character == '#' || !character.is_ascii() {
                let is_block = page::is_block(character);
                let is_frame = page::is_drawn_frame(character);
                blocks += usize::from(is_block);
                inner += usize::from(is_block && !is_frame);
                self.is_framed |= is_frame;
            }
            self.has_bar |= character == '|';
            // Nearly all cells go on from the one before.
            if next == NOWHERE || goes_on != Some(next) {
                continue;
            }
            let rest = &cells[at..if at < ink { ink } else { end }];
            let run = rest.iter().zip(next..).take_while(|(cell, origin)| {
                is_plain(cell.c) && !page::is_spacer(cell) && tap::origin(cell) == Some(*origin)
            });
            let run = run.count();
            if run > 0 {
                self.text.extend(rest[..run].iter().map(|cell| cell.c));
                at += run;
                next += run as u64;
                goes_on = Some(next);
                newest = newest.max(Some(next - 1));
                last = last.max(next);
            }
        }
        if ink == end {
            self.newest_ink = newest;
        }
        self.fingerprint = newest.map(|newest| (mix(mix(hash, next), end as u64).max(1), newest));
        self.blocks = blocks >= page::MANY_BLOCKS;
        self.is_framed |= self.has_bar;
        self.bounds = (oldest != NOWHERE).then_some((oldest, last));
        self.is_dense = if hidden {
            let shown = |cell: &&Cell| !cell.flags.contains(Flags::WIDE_CHAR_SPACER);
            page::is_dense(cells.iter().filter(shown).map(|cell| cell.c))
        } else {
            inner >= page::MANY_BLOCKS || page::has_dense_part(&self.text, self.is_framed)
        };
    }

    /// The byte that drew its first character, and the one that would go on from its
    /// last one; [`NOWHERE`] if no byte did.
    pub fn first_origin(&self) -> u64 {
        self.runs.first().map_or(NOWHERE, |run| run.origin)
    }

    pub fn next_origin(&self) -> u64 {
        match self.runs.last() {
            Some(run) if run.origin != NOWHERE => run.origin + (self.text.len() - run.at) as u64,
            _ => NOWHERE,
        }
    }

    /// A kept row that is not what the screen shows would hide a secret from the
    /// rules, so tests look at every one again.
    #[cfg(all(test, debug_assertions))]
    fn check(&self, cells: &[Cell], blanks: bool, line: i32) {
        let mut now = Self::default();
        now.look(cells, usize::MAX, blanks);
        now.hash = self.hash;
        now.of = self.of;
        assert_eq!(&now, self, "row {line}");
    }
}

#[cfg(test)]
#[path = "sight_tests.rs"]
mod tests;
