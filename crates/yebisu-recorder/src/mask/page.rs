//! A still picture of some rows: their text, and which byte of the output
//! drew each character. The rules read pages, never the emulator, so what was
//! on the screen can be judged after it is gone.

use super::{plain::colour, sight::Sight};
use alacritty_terminal::term::cell::{Cell, Flags};
use std::ops::Range;
use unicode_width::UnicodeWidthChar;

/// The origin of a cell that no byte drew.
pub(super) const NOWHERE: u64 = u64::MAX;
/// Rows and bytes that a page hands on to the next one, at most.
const MAX_TAIL_ROWS: usize = 128;
const MAX_TAIL_BYTES: usize = 16 << 10;
/// Bytes a row counts for.
const ROW: usize = 24;

/// From byte `at` of the text on, each character was drawn by the byte that
/// follows the one before it, starting at `origin`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Run {
    pub at: usize,
    pub origin: u64,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Row {
    pub start: usize,
    pub end: usize,
    /// The terminal broke the line here; it goes on in the next row.
    pub wraps: bool,
    /// Has block characters, which can be a QR code.
    pub blocks: bool,
    /// It can have frames.
    pub framed: bool,
    /// Of its text; 0 if nobody asked for it.
    pub hash: u64,
    /// The row above goes on here, but other output began this one.
    apart: bool,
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
    /// A row other than the first one is `apart`.
    has_apart: bool,
    /// Such rows are read as lines of their own.
    reads_apart: bool,
}

pub(super) fn mix(hash: u64, value: u64) -> u64 {
    (hash ^ value)
        .wrapping_mul(0x9e37_79b9_7f4a_7c15)
        .rotate_left(29)
}

pub(super) fn is_spacer(cell: &Cell) -> bool {
    cell.flags
        .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
}

pub(super) fn is_blank(cell: &Cell) -> bool {
    matches!(cell.c, ' ' | '\t')
}

pub(super) fn wraps(cells: &[Cell]) -> bool {
    cells
        .last()
        .is_some_and(|cell| cell.flags.contains(Flags::WRAPLINE))
}

/// Characters that nobody sees. One inside a value must not part it.
pub(super) fn is_invisible(character: char) -> bool {
    matches!(character,
        '\u{ad}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}' | '\u{feff}')
}

/// Characters that frame text; a value broken inside a box has them on both
/// sides of every piece.
pub(super) fn is_frame(character: char) -> bool {
    character == '|' || is_drawn_frame(character)
}

/// Frames that are nothing else. The ASCII bar is also a pipe, and a sign in
/// passwords.
pub(super) fn is_drawn_frame(character: char) -> bool {
    // Nearly every character ends here.
    ('│'..='▕').contains(&character)
        && matches!(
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
pub(super) fn is_block(character: char) -> bool {
    matches!(character, '\u{2580}'..='\u{259f}' | '#')
}

/// Characters of a piece that could be the middle of a value, and blocks in a
/// row that could be one of a QR code.
const DENSE: usize = 8;
pub(super) const MANY_BLOCKS: usize = 10;

/// Whether a row could be the middle of a value that a program broke itself:
/// between two of its frames there is one piece without blanks. Rows of a QR
/// code count too.
pub(super) fn is_dense(row: impl Iterator<Item = char>) -> bool {
    let (mut blocks, mut length, mut ended, mut broken) = (0, 0, false, false);
    for character in row {
        if is_frame(character) {
            if length >= DENSE && !broken {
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
    (length >= DENSE && !broken) || blocks >= MANY_BLOCKS
}

/// The same for a row without that many blocks, and without characters that
/// nobody sees. `framed` says whether it can have frames.
pub(super) fn has_dense_part(text: &str, framed: bool) -> bool {
    let is_one = |part: &str| {
        let word = part.trim_matches(is_margin);
        word.len() >= DENSE
            && !word.contains(is_margin)
            && (word.is_ascii() || word.chars().count() >= DENSE)
    };
    if framed {
        text.split(is_frame).any(is_one)
    } else {
        is_one(text)
    }
}

/// The same for text without characters that nobody sees.
fn is_dense_text(text: &str) -> bool {
    if !text.is_ascii() || text.contains('#') {
        return is_dense(text.chars());
    }
    has_dense_part(text, true)
}

impl Page {
    /// A page for texts that are not on the screen.
    pub fn prose() -> Self {
        Self {
            prose: true,
            ..Self::default()
        }
    }

    /// One for a text that is still to come: see [`go_on`](Self::go_on).
    pub fn empty_line() -> Self {
        let mut page = Self::prose();
        page.push_text("", 0);
        page
    }

    /// Makes room for more: rows, runs and bytes.
    pub fn reserve(&mut self, (rows, runs, bytes): (usize, usize, usize)) {
        self.rows.reserve_exact(rows);
        self.runs.reserve_exact(runs);
        self.text.reserve_exact(bytes);
    }

    /// An empty page in the memory of this one.
    pub fn emptied(mut self) -> Self {
        self.text.clear();
        self.rows.clear();
        self.runs.clear();
        Self {
            text: self.text,
            rows: self.rows,
            runs: self.runs,
            ..Self::default()
        }
    }

    /// Stands for everything the rules see of this page, if its rows were
    /// hashed. The brightness of its colours is not in it.
    pub fn key(&self) -> Option<u64> {
        let start = u64::from(self.goes_on) << 1 | u64::from(self.full_screen);
        let rows = 0..self.rows.len();
        self.key_from(start, &rows).filter(|_| !self.prose)
    }

    /// The same for some of its rows.
    pub fn key_of(&self, rows: &Range<usize>) -> Option<u64> {
        self.key_from(4, rows)
    }

    fn key_from(&self, start: u64, rows: &Range<usize>) -> Option<u64> {
        let first = rows.start;
        let mut rows = self.rows.get(rows.clone())?.iter().enumerate();
        rows.try_fold(start, |key, (at, row)| {
            let ends = self.reads_apart && self.is_apart(first + at + 1);
            let kind = u64::from(row.wraps && !ends) << 1 | u64::from(row.blocks);
            (row.hash != 0).then(|| mix(mix(key, row.hash), kind))
        })
    }

    /// A terminal remembers that it broke a line at the end of a row also when the
    /// row below was erased and something else was written there. Whether that was
    /// so, or only the rest of the line was drawn again, nobody can tell: such rows
    /// are read as one line, and again as two. From now on this page reads in the
    /// second way, or in the first. False if it has no such rows.
    pub fn read_apart(&mut self, apart: bool) -> bool {
        self.reads_apart = apart && self.has_apart;
        self.has_apart
    }

    pub fn reads_apart(&self) -> bool {
        self.reads_apart
    }

    /// Whether the line that `row` is in goes on in the next one.
    pub fn runs_on(&self, row: usize) -> bool {
        self.runs_on_in(row, self.reads_apart)
    }

    fn runs_on_in(&self, row: usize, apart: bool) -> bool {
        self.rows.get(row).is_some_and(|row| row.wraps) && !(apart && self.is_apart(row + 1))
    }

    /// Whether other output began `row` than the line it seems to be in.
    pub fn is_apart(&self, row: usize) -> bool {
        self.rows.get(row).is_some_and(|row| row.apart)
    }

    /// The byte that would go on from the last character, if the last line goes on.
    fn next_origin(&self) -> Option<u64> {
        self.rows.last().filter(|row| row.wraps)?;
        self.runs.last().map(|run| match run.origin {
            NOWHERE => NOWHERE,
            origin => origin + (self.text.len() - run.at) as u64,
        })
    }

    /// Adds the row whose runs begin with `first` behind one that goes on and ended
    /// before byte `next`.
    fn add_below(&mut self, mut row: Row, first: usize, next: u64) {
        let run = self.runs.get(first).filter(|_| row.start < row.end);
        match (run, self.rows.last_mut()) {
            (Some(run), _) => row.apart = next == NOWHERE || run.origin != next,
            // A line is broken only when a letter is printed below: here it was erased.
            (None, Some(above)) => above.wraps = false,
            (None, None) => {}
        }
        self.has_apart |= row.apart;
        self.rows.push(row);
    }

    /// Bytes this page has room for.
    pub fn room(&self) -> usize {
        self.text.capacity()
            + self.rows.capacity() * size_of::<Row>()
            + self.runs.capacity() * size_of::<Run>()
    }

    /// Bytes this page takes, nearly.
    pub fn weight(&self) -> usize {
        self.text.len() + self.rows.len() * ROW + self.runs.len() * size_of::<Run>()
    }

    /// Adds a row of the screen. `base` turns the emulator's offsets into
    /// those of the recording.
    pub fn push_row(&mut self, row: &Sight, base: u64) {
        let (start, first, next) = (self.text.len(), self.runs.len(), self.next_origin());
        self.text.push_str(&row.text);
        self.runs.extend(row.runs.iter().map(|run| Run {
            at: start + run.at,
            origin: match run.origin {
                NOWHERE => NOWHERE,
                origin => origin + base,
            },
        }));
        if let Some((oldest, newest)) = row.bounds {
            self.widen(oldest + base, newest + base);
        }
        let row = Row {
            start,
            end: self.text.len(),
            wraps: row.wraps,
            blocks: row.blocks,
            framed: row.is_framed,
            hash: row.hash,
            apart: false,
        };
        match next {
            Some(next) => self.add_below(row, first, next),
            None => self.rows.push(row),
        }
    }

    /// Adds a line that was only printed: text, tabs and colours. Its first
    /// byte is byte `origin` of the recording. The same row would come out of
    /// the emulator, but for the breaks at the edge of the screen.
    pub fn push_line(&mut self, line: &str, origin: u64, blanks: bool) {
        let (start, first, next) = (self.text.len(), self.runs.len(), self.next_origin());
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
            // Runs that began in what is gone would be taken for the next row.
            let kept = self.runs[first..].partition_point(|run| run.at < end);
            self.runs.truncate(first + kept);
        }
        let text = &self.text[start..];
        let drawn = !text.is_ascii() || text.contains('#');
        let blocks = drawn && text.chars().filter(|c| is_block(*c)).count() >= MANY_BLOCKS;
        let row = Row {
            start,
            end: self.text.len(),
            wraps: false,
            blocks,
            framed: true,
            hash: 0,
            apart: false,
        };
        match next {
            Some(next) => self.add_below(row, first, next),
            None => self.rows.push(row),
        }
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
            framed: true,
            hash: 0,
            apart: false,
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
            row.hash = 0;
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
            self.has_apart |= row.apart && !self.rows.is_empty();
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
                || is_dense_text(&self.text[row.range()])
                || (from > 1 && self.rows[from - 2].wraps);
            from -= 1;
            if !goes_on {
                break;
            }
        }
        let mut tail = Self::default();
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
    /// them, as the page is read now. Each is a range of [`rows`](Self::rows).
    pub fn lines(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        let mut next = 0;
        std::iter::from_fn(move || {
            let first = next;
            while self.runs_on(next) {
                next += 1;
            }
            next = (next + 1).min(self.rows.len());
            (first < next).then_some(first..next)
        })
    }

    /// The part of the text that is one line with `range`.
    pub fn line_around(&self, range: &Range<usize>) -> Range<usize> {
        self.line_in(range, self.reads_apart)
    }

    /// The same in both ways to read this page; they are equal nearly everywhere.
    pub fn lines_around(&self, range: &Range<usize>) -> [Range<usize>; 2] {
        let line = self.line_in(range, false);
        let apart = self.has_apart.then(|| self.line_in(range, true));
        [line.clone(), apart.unwrap_or(line)]
    }

    fn line_in(&self, range: &Range<usize>, apart: bool) -> Range<usize> {
        let row_of = |at: usize| self.rows.partition_point(|row| row.end <= at);
        let mut first = row_of(range.start);
        let mut last = row_of(range.end.saturating_sub(1)).max(first);
        while first > 0 && self.runs_on_in(first - 1, apart) {
            first -= 1;
        }
        while self.runs_on_in(last, apart) {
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
