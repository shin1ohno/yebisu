//! Where a copy-mode key takes the cursor. Rows count from the top of the
//! pane's history and columns are the frame's, as in `long_selection.rs`.
//! A step reads only the rows on screen: one that leaves them names a row and
//! what to look for in it, and lands once that row is drawn.
use crate::handoff::cells;
use sheprd_client::protocol::{CellData, SurfaceRect};
use std::ops::Range;

type Place = (u32, u16);

/// One key, by what it does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Key {
    Left,
    Right,
    Down,
    Up,
    LineStart,
    FirstText,
    LineEnd,
    Word,
    WordEnd,
    WordBack,
    Top,
    Bottom,
    Page { down: bool, half: bool },
    Mark(Mark),
    OtherEnd,
    Copy,
    Cancel,
    Leave,
}

/// What a selection takes between its ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mark {
    Cells,
    Lines,
    Block,
}

impl Key {
    /// The key vi and Herdr's own copy mode give it.
    pub(super) fn read(key: &str, shift: bool, control: bool) -> Option<Self> {
        let page = |down, half| Some(Self::Page { down, half });
        if control {
            return match key {
                "u" => page(false, true),
                "d" => page(true, true),
                "b" => page(false, false),
                "f" => page(true, false),
                "v" => Some(Self::Mark(Mark::Block)),
                "c" => Some(Self::Leave),
                _ => None,
            };
        }
        Some(match (key, shift) {
            ("left", _) | ("h", false) => Self::Left,
            ("right", _) | ("l", false) => Self::Right,
            ("down", _) | ("j", false) => Self::Down,
            ("up", _) | ("k", false) => Self::Up,
            ("pageup", _) => return page(false, false),
            ("pagedown", _) => return page(true, false),
            ("home", _) | ("0", false) => Self::LineStart,
            ("end", _) | ("$", _) | ("4", true) => Self::LineEnd,
            ("^", _) | ("6", true) => Self::FirstText,
            ("w", false) => Self::Word,
            ("e", false) => Self::WordEnd,
            ("b", false) => Self::WordBack,
            // The second g of `gg` changes nothing.
            ("g", false) => Self::Top,
            ("g", true) => Self::Bottom,
            ("v", false) | ("space", _) => Self::Mark(Mark::Cells),
            ("v", true) => Self::Mark(Mark::Lines),
            ("o", false) => Self::OtherEnd,
            ("y", false) | ("enter", _) => Self::Copy,
            ("escape", _) => Self::Cancel,
            ("q", false) => Self::Leave,
            _ => return None,
        })
    }

    /// Whether a held key goes on doing it.
    pub(super) fn repeats(self) -> bool {
        !matches!(
            self,
            Self::Mark(_) | Self::OtherEnd | Self::Copy | Self::Cancel | Self::Leave
        )
    }

    /// The key a typed character stands for.
    pub(super) fn typed(c: char) -> Option<Self> {
        if c == ' ' {
            return Self::read("space", false, false);
        }
        let lower = c.to_ascii_lowercase().to_string();
        Self::read(&lower, c.is_ascii_uppercase(), false)
    }
}

/// Where in its row the cursor goes once the row is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Land {
    Column(u16),
    FirstText,
    WordEnd,
    LastWord,
}

/// The rows of the pane on screen, and the ones it can be scrolled to.
pub(super) struct Screen<'a> {
    pub(super) cells: &'a [CellData],
    pub(super) width: u16,
    pub(super) rect: SurfaceRect,
    pub(super) top: u32,
    pub(super) rows: Range<u32>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    Blank,
    Word,
    Mark,
}

fn class(cell: &CellData) -> Class {
    match cell.symbol.chars().next() {
        None => Class::Blank,
        Some(c) if c.is_whitespace() => Class::Blank,
        Some(c) if c == '_' || c.is_alphanumeric() || !c.is_ascii() => Class::Word,
        Some(_) => Class::Mark,
    }
}

/// The columns of `line` where a run of one class starts and ends, blanks
/// left out. A column is a glyph's first.
fn words(line: &[CellData]) -> Vec<(usize, usize)> {
    let mut words: Vec<(usize, usize)> = Vec::new();
    let mut before = Class::Blank;
    let going_on = cells::continuations(line);
    for (column, cell) in line.iter().enumerate().filter(|(c, _)| !going_on[*c]) {
        let class = class(cell);
        match words.last_mut() {
            Some(word) if class == before && class != Class::Blank => word.1 = column,
            _ if class != Class::Blank => words.push((column, column)),
            _ => {}
        }
        before = class;
    }
    words
}

impl Screen<'_> {
    pub(super) fn draws(&self, row: u32) -> bool {
        row >= self.top && row - self.top < u32::from(self.rect.height)
    }

    /// The cells of `row` in the pane; none when it is not drawn.
    pub(super) fn line(&self, row: u32) -> &[CellData] {
        if !self.draws(row) {
            return &[];
        }
        let row = usize::from(self.rect.y) + (row - self.top) as usize;
        let start = row * usize::from(self.width) + usize::from(self.rect.x);
        let end = start + usize::from(self.rect.width);
        self.cells.get(start..end).unwrap_or(&[])
    }

    fn column(&self, index: usize) -> u16 {
        u16::try_from(index).map_or(self.rect.x, |index| self.rect.x.saturating_add(index))
    }

    /// The columns of the glyph at `column`.
    pub(super) fn glyph(&self, (row, column): Place) -> Range<u16> {
        let going_on = cells::continuations(self.line(row));
        let at = usize::from(column.saturating_sub(self.rect.x));
        let start = (0..=at).rev().find(|c| going_on.get(*c) == Some(&false));
        let start = start.unwrap_or(at);
        let next = (start + 1..going_on.len()).find(|c| !going_on[*c]);
        self.column(start)..self.column(next.unwrap_or(going_on.len().max(start + 1)))
    }

    /// The column `land` names in `row`, which is drawn.
    pub(super) fn land(&self, row: u32, land: Land) -> u16 {
        let words = words(self.line(row));
        let column = match land {
            Land::Column(column) => column.min(self.last_column()),
            Land::FirstText => self.column(words.first().map_or(0, |word| word.0)),
            Land::WordEnd => self.column(words.first().map_or(0, |word| word.1)),
            Land::LastWord => self.column(words.last().map_or(0, |word| word.0)),
        };
        self.glyph((row, column)).start
    }

    fn last_column(&self) -> u16 {
        self.column(usize::from(self.rect.width.max(1) - 1))
    }

    /// Where `key` goes from `at`, whose row is drawn; `want` is the column
    /// that steps between rows keep. `None` for a key that moves nothing.
    pub(super) fn step(&self, key: Key, at: Place, want: u16) -> Option<(u32, Land)> {
        let (row, column) = at;
        let last = self.rows.end.saturating_sub(1);
        let to = |row: u32| (row.clamp(self.rows.start, last), Land::Column(want));
        let here = |column| Some((row, Land::Column(column)));
        let page = |half: bool| {
            let height = u32::from(self.rect.height);
            if half { height / 2 } else { height }.max(1)
        };
        match key {
            Key::Left => here(self.glyph(at).start.max(self.rect.x + 1) - 1),
            Key::Right => {
                let next = self.glyph(at).end;
                here(if next > self.last_column() {
                    column
                } else {
                    next
                })
            }
            Key::LineStart => here(self.rect.x),
            Key::FirstText => Some((row, Land::FirstText)),
            Key::LineEnd => {
                let line = self.line(row);
                let end = line.iter().rposition(|cell| class(cell) != Class::Blank);
                here(self.column(end.unwrap_or(0)))
            }
            Key::Down => Some(to(row.saturating_add(1))),
            Key::Up => Some(to(row.saturating_sub(1))),
            Key::Top => Some((self.rows.start, Land::FirstText)),
            Key::Bottom => Some((last, Land::FirstText)),
            Key::Page { down: true, half } => Some(to(row.saturating_add(page(half)))),
            Key::Page { down: false, half } => Some(to(row.saturating_sub(page(half)))),
            Key::Word | Key::WordEnd | Key::WordBack => Some(self.word(key, at)),
            Key::Mark(_) | Key::OtherEnd | Key::Copy | Key::Cancel | Key::Leave => None,
        }
    }

    /// The next word's start or end, or the start of this one or the one
    /// before. In another row that is the first or the last word there; an
    /// empty row stops the step, as in vi.
    fn word(&self, key: Key, (row, column): Place) -> (u32, Land) {
        let at = usize::from(column.saturating_sub(self.rect.x));
        let words = words(self.line(row));
        let mut starts = words.iter().map(|word| word.0);
        let (found, beside, land) = match key {
            Key::WordBack => (
                starts.rfind(|start| *start < at),
                row.checked_sub(1),
                Land::LastWord,
            ),
            Key::WordEnd => (
                words.iter().map(|word| word.1).find(|end| *end > at),
                row.checked_add(1),
                Land::WordEnd,
            ),
            _ => (
                starts.find(|start| *start > at),
                row.checked_add(1),
                Land::FirstText,
            ),
        };
        match (found, beside.filter(|row| self.rows.contains(row))) {
            (Some(index), _) => (row, Land::Column(self.column(index))),
            (None, Some(beside)) => (beside, land),
            // The end of the pane: the last word's end, or its first column.
            (None, None) if key == Key::WordBack => (row, Land::Column(self.rect.x)),
            (None, None) => {
                let end = words.last().map_or(at, |word| word.1.max(at));
                (row, Land::Column(self.column(end)))
            }
        }
    }
}

#[cfg(test)]
#[path = "motion_tests.rs"]
mod tests;
