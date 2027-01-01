//! One row of a screen as the extractor compares and writes it.

use alacritty_terminal::term::cell::{Cell, Flags};
use std::hash::{BuildHasher, RandomState};

/// Marks of one letter that are written down; more are noise.
const MAX_MARKS: usize = 8;

/// A row's text, its folded form, and where on the row it stands.
#[derive(Debug, Clone, Default)]
pub(super) struct Row {
    /// Without trailing blanks, unless the row goes on in the next one.
    pub text: String,
    /// `text` as search compares it, but for [`without_bullet`].
    pub folded: String,
    /// Tells rows apart; see [`Prints::of`].
    pub print: u64,
    /// The same for `folded`: equal for rows that say the same.
    pub words: u64,
    /// The terminal wrapped this row: the next one continues it.
    pub wraps: bool,
    /// Columns of the first and behind the last character that is neither a
    /// blank nor part of a frame.
    left: u16,
    right: u16,
    /// Where text on this row has to end: the frame behind it, or the edge.
    edge: u16,
    /// Cells up to the first blank: what did not fit on the row above, if a
    /// program wrapped the text here. A Japanese sentence is one such word.
    word: u16,
}

/// Fingerprints of rows. The key is random, so no program can write two rows
/// that look the same to the extractor and different to a person.
#[derive(Debug, Clone)]
pub(super) struct Prints(pub u64);

impl Prints {
    pub fn new() -> Self {
        Self(RandomState::new().hash_one(0_u8) | 1)
    }

    fn mix(state: u64, value: u64) -> u64 {
        let wide =
            u128::from(state ^ value).wrapping_mul(0x9e37_79b9_7f4a_7c15_f39c_c060_5ced_c835);
        (wide >> 64) as u64 ^ wide as u64
    }

    /// The fingerprint of a row's characters; equal rows have equal ones. Every
    /// look asks for every row, so three characters are mixed at a time.
    pub fn of(&self, cells: &[Cell]) -> u64 {
        // What is no three characters: fewer, marks, and blanks at the end.
        const FEWER: u64 = 1 << 63;
        const MARK: u64 = FEWER | 3 << 61;
        let blank = |cell: &Cell| cell.c == ' ' && cell.extra.is_none();
        let end = cells.iter().rposition(|cell| !blank(cell));
        let end = end.map_or(0, |last| last + 1);
        let mut state = self.0;
        let (mut held, mut count) = (0, 0);
        let few = |held: u64, count: u64| match count {
            3 => held,
            _ => held | FEWER | count << 61,
        };
        for cell in &cells[..end] {
            held = held << 21 | u64::from(u32::from(cell.c));
            count += 1;
            if count == 3 || cell.extra.is_some() {
                state = Self::mix(state, few(held, count));
                (held, count) = (0, 0);
            }
            if cell.extra.is_some() {
                for mark in cell.zerowidth().unwrap_or(&[]).iter().take(MAX_MARKS) {
                    state = Self::mix(state, u64::from(u32::from(*mark)) | MARK);
                }
            }
        }
        if count > 0 {
            state = Self::mix(state, few(held, count));
        }
        // Blanks at the end say nothing, unless the row goes on.
        if wraps(cells) {
            Self::mix(state, (cells.len() - end) as u64 | FEWER)
        } else {
            state
        }
    }

    /// The fingerprint of any bytes.
    pub fn bytes(&self, bytes: &[u8]) -> u64 {
        let mut state = Self::mix(self.0, bytes.len() as u64);
        for chunk in bytes.chunks(8) {
            let mut word = [0; 8];
            word[..chunk.len()].copy_from_slice(chunk);
            state = Self::mix(state, u64::from_le_bytes(word));
        }
        state
    }
}

fn wraps(cells: &[Cell]) -> bool {
    cells
        .last()
        .is_some_and(|cell| cell.flags.contains(Flags::WRAPLINE))
}

fn column(at: usize) -> u16 {
    u16::try_from(at).unwrap_or(u16::MAX)
}

/// A blank, or a line that frames text without being part of it.
pub(super) fn frames(c: char) -> bool {
    matches!(c, ' ' | '\t' | '|' | '\u{2500}'..='\u{259f}')
}

/// A row without an asterisk that stands alone before its words. Programs turn a
/// spinner through `·`, `*` and `✻`, or mark a choice with it: a row that differs
/// in this sign only says nothing new. Search knows `*`, so it stays in the text.
pub(super) fn without_bullet(text: &str) -> &str {
    let words = text.trim_start_matches(frames);
    words.strip_prefix("* ").unwrap_or(text)
}

impl Row {
    pub fn read(cells: &[Cell], prints: &Prints) -> Self {
        Self::known(cells, prints.of(cells), prints)
    }

    /// Reads a row whose fingerprint was taken before.
    pub fn known(cells: &[Cell], print: u64, prints: &Prints) -> Self {
        let wraps = wraps(cells);
        // Most of a row is empty; what is behind the last letter is not read.
        let end = if wraps {
            cells.len()
        } else {
            let blank = |cell: &Cell| matches!(cell.c, ' ' | '\t') && cell.extra.is_none();
            cells
                .iter()
                .rposition(|cell| !blank(cell))
                .map_or(0, |last| last + 1)
        };
        let mut row = Self {
            text: String::with_capacity(end),
            print,
            wraps,
            edge: column(cells.len()),
            ..Self::default()
        };
        let mut frame = None;
        let mut in_word = true;
        for (at, cell) in cells[..end].iter().enumerate() {
            let c = cell.c;
            if c.is_ascii_graphic() && c != '|' && cell.extra.is_none() {
                row.text.push(c);
                row.reach(at, 1, in_word);
                frame = None;
                continue;
            }
            if cell
                .flags
                .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
            {
                continue;
            }
            // `Term` stores a tab in the cell it started from.
            row.text.push(if c == '\t' { ' ' } else { c });
            let marks = cell.zerowidth().unwrap_or(&[]);
            row.text.extend(marks.iter().take(MAX_MARKS));
            if frames(c) {
                in_word &= row.right == 0;
                if !matches!(c, ' ' | '\t') {
                    frame = Some(column(at));
                }
                continue;
            }
            let wide = cell.flags.contains(Flags::WIDE_CHAR);
            row.reach(at, 1 + u16::from(wide), in_word);
            frame = None;
        }
        row.edge = frame.filter(|_| row.right > 0).unwrap_or(row.edge);
        row.folded.reserve(row.text.len());
        crate::normal::fold(without_bullet(&row.text), &mut row.folded);
        row.words = prints.bytes(row.folded.as_bytes());
        row
    }

    /// Takes in a character of `width` cells that is text.
    fn reach(&mut self, at: usize, width: u16, in_word: bool) {
        let at = column(at);
        if self.right == 0 {
            self.left = at;
        }
        self.right = at.saturating_add(width);
        if in_word {
            self.word = self.right - self.left;
        }
    }

    /// Nothing to read: blank, or only a frame.
    pub fn is_blank(&self) -> bool {
        self.folded.is_empty()
    }
}

/// How much shorter than it could be a full row may end: padding, and Japanese
/// line-breaking rules that carry a character over.
const SLACK: u16 = 4;
/// A row narrower than this is not one that a program had to break.
const NARROWEST: u16 = 16;

/// Whether text goes on in the row below.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Flow {
    /// It ends here: there was room for the next word.
    Ends,
    /// The next word would have made this row wider than those around it.
    May,
    /// The next word does not fit on this row.
    Full,
    /// The terminal wrapped the row.
    Wraps,
}

/// Cells that a row needs to hold the next word too.
fn needed(right: usize, word: usize, edge: usize) -> usize {
    // A word longer than a row is broken where the row ends.
    right + 1 + word.min(edge / 2) + usize::from(SLACK)
}

/// Whether text that ends at `right` has no room for the next word.
pub(super) fn is_full(right: usize, word: usize, edge: usize) -> bool {
    needed(right, word, edge) > edge
}

/// How the text of `rows[at]` goes on in the row below it. A wrong answer that
/// joins too much costs a repeated row; one that joins too little can lose a
/// phrase that runs across.
pub(super) fn flow<'a>(rows: impl Fn(usize) -> Option<&'a Row>, at: usize) -> Flow {
    let (Some(row), Some(below)) = (rows(at), rows(at + 1)) else {
        return Flow::Ends;
    };
    if row.wraps {
        return Flow::Wraps;
    }
    if row.is_blank() || below.is_blank() || row.right - row.left < NARROWEST {
        return Flow::Ends;
    }
    let edge = row.edge.min(below.edge);
    if is_full(row.right.into(), below.word.into(), edge.into()) {
        return Flow::Full;
    }
    let needed = needed(row.right.into(), below.word.into(), edge.into());
    let around = [at.checked_sub(1), Some(at), Some(at + 1), Some(at + 2)];
    let widest = around
        .into_iter()
        .filter_map(|at| rows(at?))
        .map(|row| usize::from(row.right))
        .max();
    if widest.is_some_and(|widest| needed > widest) {
        Flow::May
    } else {
        Flow::Ends
    }
}
