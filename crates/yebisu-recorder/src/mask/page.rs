//! A still picture of some rows: their text, and which byte of the output
//! drew each character. The rules read pages, never the emulator, so what was
//! on the screen can be judged after it is gone.

use super::plain::colour;
use alacritty_terminal::term::cell::{Cell, Flags};
use std::ops::Range;
use unicode_width::UnicodeWidthChar;
use yebisu_recall::tap;

/// The origin of a cell that no byte drew.
const NOWHERE: u64 = u64::MAX;
/// Rows and bytes that a page hands on to the next one, at most.
const MAX_TAIL_ROWS: usize = 128;
const MAX_TAIL_BYTES: usize = 16 << 10;

/// From byte `at` of the text on, each character was drawn by the byte that
/// follows the one before it, starting at `origin`.
#[derive(Debug, Clone, Copy)]
struct Run {
    at: usize,
    origin: u64,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Row {
    pub start: usize,
    pub end: usize,
    /// The terminal broke the line here; it goes on in the next row.
    pub wraps: bool,
    /// Has block characters, which can be a QR code.
    pub blocks: bool,
}

impl Row {
    pub fn range(&self) -> Range<usize> {
        self.start..self.end
    }
}

/// Characters whose bytes lie next to each other in the output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Stretch<'a> {
    pub origin: u64,
    pub text: &'a str,
}

#[derive(Debug, Clone, Default)]
pub(super) struct Page {
    /// The rows one after another, without line ends.
    pub text: String,
    pub rows: Vec<Row>,
    runs: Vec<Run>,
    /// One after the youngest byte that drew anything here.
    pub newest: u64,
    /// The oldest one.
    pub oldest: u64,
    /// Rows of a full-screen program.
    pub full_screen: bool,
    /// Its last rows come again with what follows them.
    pub goes_on: bool,
    /// Not rows of a screen but a title, an argument vector or a link.
    pub prose: bool,
}

/// What tells this row apart from any other one: which bytes drew it. `None`
/// for a row that nothing is printed on.
pub(super) fn fingerprint(cells: &[Cell], blanks: bool) -> Option<(u64, u64)> {
    let end = content_end(cells, blanks);
    let mix = |hash: u64, value: u64| {
        (hash ^ value)
            .wrapping_mul(0x9e37_79b9_7f4a_7c15)
            .rotate_left(29)
    };
    let (mut hash, mut expected, mut newest) = (1, NOWHERE, None);
    for cell in &cells[..end] {
        if is_spacer(cell) {
            continue;
        }
        let Some(origin) = tap::origin(cell) else {
            // The run ends here. Without its length the row would look judged
            // when it grows up to text that stands further to the right.
            if expected != NOWHERE {
                hash = mix(hash, expected);
            }
            expected = NOWHERE;
            continue;
        };
        if origin != expected {
            hash = mix(mix(hash, expected), origin);
        }
        newest = newest.max(Some(origin));
        expected = origin + cell.c.len_utf8() as u64;
    }
    newest.map(|newest| (mix(mix(hash, expected), end as u64).max(1), newest))
}

fn is_spacer(cell: &Cell) -> bool {
    cell.flags
        .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
}

fn is_blank(cell: &Cell) -> bool {
    matches!(cell.c, ' ' | '\t')
}

pub(super) fn wraps(cells: &[Cell]) -> bool {
    cells
        .last()
        .is_some_and(|cell| cell.flags.contains(Flags::WRAPLINE))
}

/// Whether nothing is shown on a row.
pub(super) fn is_empty(cells: &[Cell]) -> bool {
    cells.iter().all(is_blank)
}

/// Characters that nobody sees. One inside a value must not part it.
fn is_invisible(character: char) -> bool {
    matches!(character,
        '\u{ad}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}' | '\u{feff}')
}

/// Where a row ends; with `blanks`, printed ones at its end count.
fn content_end(cells: &[Cell], blanks: bool) -> usize {
    if wraps(cells) {
        return cells.len();
    }
    cells
        .iter()
        .rposition(|cell| !is_blank(cell) || (blanks && tap::origin(cell).is_some()))
        .map_or(0, |at| at + 1)
}

/// Characters that frame text; a value broken inside a box has them on both
/// sides of every piece.
pub(super) fn is_frame(character: char) -> bool {
    character == '|' || is_drawn_frame(character)
}

/// Frames that are nothing else. The ASCII bar is also a pipe, and a sign in
/// passwords.
pub(super) fn is_drawn_frame(character: char) -> bool {
    matches!(
        character,
        '│' | '┃'
            | '║'
            | '┆'
            | '┇'
            | '┊'
            | '┋'
            | '╎'
            | '╏'
            | '▏'
            | '▎'
            | '▍'
            | '▌'
            | '▐'
            | '▕'
    )
}

/// Blanks, and the marks some programs put before the first row of a text.
fn is_margin(character: char) -> bool {
    matches!(character, ' ' | '\t' | '\u{3000}' | '⎿' | '●' | '•' | '⏺')
}

/// A character that pictures are made of; `#` where there are no others.
fn is_block(character: char) -> bool {
    matches!(character, '\u{2580}'..='\u{259f}' | '#')
}

/// Whether a row could be the middle of a value that a program broke itself:
/// between two of its frames there is one piece without blanks. Rows of a QR
/// code count too.
pub(super) fn is_dense(row: impl Iterator<Item = char>) -> bool {
    let (mut blocks, mut length, mut ended, mut broken) = (0, 0, false, false);
    for character in row {
        if is_frame(character) {
            if length >= 8 && !broken {
                return true;
            }
            (length, ended, broken) = (0, false, false);
        } else if is_margin(character) {
            ended = length > 0;
        } else {
            broken |= ended;
            length += 1;
            blocks += usize::from(is_block(character));
        }
    }
    (length >= 8 && !broken) || blocks >= 10
}

impl Page {
    /// A page for texts that are not on the screen.
    pub fn prose() -> Self {
        Self {
            prose: true,
            ..Self::default()
        }
    }

    /// An empty page with room for `rows` rows of a screen.
    pub fn with_room(rows: usize) -> Self {
        Self {
            text: String::with_capacity(rows * 96),
            rows: Vec::with_capacity(rows),
            runs: Vec::with_capacity(rows * 4),
            ..Self::default()
        }
    }

    /// Bytes this page takes, nearly.
    pub fn weight(&self) -> usize {
        self.text.len() + self.rows.len() * size_of::<Row>() + self.runs.len() * size_of::<Run>()
    }

    /// Adds a row of the screen. `base` turns the emulator's offsets into
    /// those of the recording. `blanks` keeps printed blanks at the end of the
    /// row, which can be the bright half of a picture.
    pub fn push_row(&mut self, cells: &[Cell], base: u64, blanks: bool) {
        let start = self.text.len();
        let wraps = wraps(cells);
        let cells = &cells[..content_end(cells, blanks)];
        self.text.reserve(cells.len());
        // The origin that goes on from the last character; a row begins anew.
        let mut expected = None;
        let mut blocks = 0;
        for cell in cells {
            if is_spacer(cell) || is_invisible(cell.c) {
                continue;
            }
            let origin = tap::origin(cell);
            if expected != Some(origin) {
                self.end_run(expected.flatten(), base);
                let origin = origin.map_or(NOWHERE, |origin| origin + base);
                self.runs.push(Run {
                    at: self.text.len(),
                    origin,
                });
                if origin != NOWHERE {
                    self.widen(origin, origin);
                }
            }
            let character = if cell.c == '\t' { ' ' } else { cell.c };
            self.text.push(character);
            if character == '#' || !character.is_ascii() {
                blocks += usize::from(is_block(character));
            }
            expected = Some(origin.map(|origin| origin + character.len_utf8() as u64));
        }
        self.end_run(expected.flatten(), base);
        self.rows.push(Row {
            start,
            end: self.text.len(),
            wraps,
            blocks: blocks >= 10,
        });
    }

    /// Adds a line that was only printed: text, tabs and colours. Its first
    /// byte is byte `origin` of the recording. The same row would come out of
    /// the emulator, but for the breaks at the edge of the screen.
    pub fn push_line(&mut self, line: &str, origin: u64, blanks: bool) {
        let start = self.text.len();
        let mut at = 0;
        while let Some(rest) = line.get(at..).filter(|rest| !rest.is_empty()) {
            if let Some(length) = colour(rest.as_bytes()) {
                at += length;
                continue;
            }
            let end = rest.find('\x1b').unwrap_or(rest.len()).max(1);
            self.push_part(&rest[..end], origin + at as u64);
            at += end;
        }
        if !blanks {
            let end = start + self.text[start..].trim_end_matches(' ').len();
            self.text.truncate(end);
        }
        let text = &self.text[start..];
        let drawn = !text.is_ascii() || text.contains('#');
        let blocks = drawn && text.chars().filter(|c| is_block(*c)).count() >= 10;
        self.rows.push(Row {
            start,
            end: self.text.len(),
            wraps: false,
            blocks,
        });
    }

    fn push_part(&mut self, text: &str, origin: u64) {
        let simple =
            |c: char| c != '\t' && (c.is_ascii() || (c.width() != Some(0) && !is_invisible(c)));
        let mut at = 0;
        while let Some(rest) = text.get(at..).filter(|rest| !rest.is_empty()) {
            let end = rest.find(|c| !simple(c)).unwrap_or(rest.len());
            let from = origin + at as u64;
            if end > 0 {
                self.widen(from, from + end as u64);
                self.runs.push(Run {
                    at: self.text.len(),
                    origin: from,
                });
                self.text.push_str(&rest[..end]);
            }
            at += end;
            let Some(next) = rest[end..].chars().next() else {
                break;
            };
            if next == '\t' {
                self.runs.push(Run {
                    at: self.text.len(),
                    origin: NOWHERE,
                });
                self.text.push(' ');
            }
            // Marks without a width have no cell.
            at += next.len_utf8();
        }
    }

    fn end_run(&mut self, next: Option<u64>, base: u64) {
        if let Some(next) = next {
            self.newest = self.newest.max(next + base);
        }
    }

    /// Takes the bytes from `from` to `to` into the page's bounds.
    fn widen(&mut self, from: u64, to: u64) {
        self.oldest = if self.newest == 0 {
            from
        } else {
            self.oldest.min(from)
        };
        self.newest = self.newest.max(to);
    }

    /// Adds a text whose bytes lie in one piece from `origin` on.
    pub fn push_text(&mut self, text: &str, origin: u64) {
        let start = self.text.len();
        let mut from = 0;
        for part in text.split(is_invisible) {
            let at = origin + from as u64;
            if !part.is_empty() {
                self.widen(at, at + part.len() as u64);
                self.runs.push(Run {
                    at: self.text.len(),
                    origin: at,
                });
                self.text.push_str(part);
            }
            from += part.len();
            from += text[from..].chars().next().map_or(0, char::len_utf8);
        }
        self.rows.push(Row {
            start,
            end: self.text.len(),
            wraps: false,
            blocks: false,
        });
    }

    /// Adds ASCII that goes on in the last row.
    pub fn go_on(&mut self, text: &str, origin: u64) {
        if text.is_empty() {
            return;
        }
        self.widen(origin, origin + text.len() as u64);
        self.runs.push(Run {
            at: self.text.len(),
            origin,
        });
        self.text.push_str(text);
        if let Some(row) = self.rows.last_mut() {
            row.end = self.text.len();
        }
    }

    /// Adds `rows` of another page.
    pub fn append(&mut self, other: &Self, rows: Range<usize>) {
        let Some(rows) = other.rows.get(rows) else {
            return;
        };
        let (Some(first), Some(last)) = (rows.first(), rows.last()) else {
            return;
        };
        let shift = self.text.len();
        let bytes = first.start..last.end;
        self.text.push_str(&other.text[bytes.clone()]);
        for run in other.runs_in(bytes.clone()) {
            let at = run.at.max(bytes.start);
            let origin = if run.origin == NOWHERE {
                NOWHERE
            } else {
                run.origin + (at - run.at) as u64
            };
            self.runs.push(Run {
                at: at - bytes.start + shift,
                origin,
            });
        }
        for row in rows {
            self.rows.push(Row {
                start: row.start - bytes.start + shift,
                end: row.end - bytes.start + shift,
                ..*row
            });
        }
        // Bounds may be wider than the rows taken; they only keep a page longer.
        if other.newest > 0 {
            self.widen(other.oldest, other.newest);
        }
    }

    /// The last rows, as far as the next one can belong to the same line, box
    /// or block. What a page cut off is judged again with what follows it.
    pub fn tail(&self) -> Self {
        let mut from = self.rows.len();
        let mut bytes = 0;
        while from > 0 && self.rows.len() - from < MAX_TAIL_ROWS {
            let row = self.rows[from - 1];
            bytes += row.end - row.start;
            if bytes > MAX_TAIL_BYTES {
                break;
            }
            let goes_on = row.wraps
                || row.blocks
                || is_dense(self.text[row.range()].chars())
                || (from > 1 && self.rows[from - 2].wraps);
            from -= 1;
            if !goes_on {
                break;
            }
        }
        let mut tail = Self::with_room(self.rows.len() - from);
        tail.append(self, from..self.rows.len());
        tail.tighten();
        tail
    }

    /// Bounds of exactly the characters that are here.
    fn tighten(&mut self) {
        let end = self.text.len();
        let (mut oldest, mut newest) = (u64::MAX, 0);
        for (index, run) in self.runs.iter().enumerate() {
            if run.origin != NOWHERE {
                let next = self.runs.get(index + 1).map_or(end, |next| next.at);
                oldest = oldest.min(run.origin);
                newest = newest.max(run.origin + (next - run.at) as u64);
            }
        }
        self.newest = newest;
        self.oldest = if newest == 0 { 0 } else { oldest };
    }

    /// Runs that touch `bytes`.
    fn runs_in(&self, bytes: Range<usize>) -> &[Run] {
        let first = self
            .runs
            .partition_point(|run| run.at <= bytes.start)
            .saturating_sub(1);
        let last = self.runs.partition_point(|run| run.at < bytes.end);
        &self.runs[first.min(last)..last]
    }

    /// Which bytes of the output drew the characters of `range`.
    pub fn stretches(
        &self,
        range: Range<usize>,
    ) -> impl DoubleEndedIterator<Item = Stretch<'_>> + '_ {
        let range =
            self.text.floor_char_boundary(range.start)..self.text.ceil_char_boundary(range.end);
        let runs = self.runs_in(range.clone());
        runs.iter().enumerate().filter_map(move |(index, run)| {
            let from = run.at.max(range.start);
            let to = runs.get(index + 1).map_or(range.end, |next| next.at);
            (run.origin != NOWHERE && from < to).then(|| Stretch {
                origin: run.origin + (from - run.at) as u64,
                text: &self.text[from..to],
            })
        })
    }

    /// Lines as the program wrote them: rows joined where the terminal broke
    /// them. Each is a range of [`rows`](Self::rows).
    pub fn lines(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        let mut next = 0;
        std::iter::from_fn(move || {
            let first = next;
            while self.rows.get(next).is_some_and(|row| row.wraps) {
                next += 1;
            }
            next = (next + 1).min(self.rows.len());
            (first < next).then_some(first..next)
        })
    }

    /// The part of the text that is one line with `range`.
    pub fn line_around(&self, range: &Range<usize>) -> Range<usize> {
        let row_of = |at: usize| self.rows.partition_point(|row| row.end <= at);
        let mut first = row_of(range.start);
        let mut last = row_of(range.end.saturating_sub(1)).max(first);
        while first > 0 && self.rows[first - 1].wraps {
            first -= 1;
        }
        while self.rows.get(last).is_some_and(|row| row.wraps) {
            last += 1;
        }
        self.bytes_of(&(first..last + 1))
    }

    pub fn bytes_of(&self, rows: &Range<usize>) -> Range<usize> {
        let last = rows.end.min(self.rows.len()).wrapping_sub(1);
        match (self.rows.get(rows.start), self.rows.get(last)) {
            (Some(first), Some(last)) => first.start..last.end,
            _ => 0..0,
        }
    }
}

#[cfg(test)]
#[path = "page_tests.rs"]
mod tests;
