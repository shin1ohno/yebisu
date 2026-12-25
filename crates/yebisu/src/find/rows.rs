//! Matches of a query in terminal rows (issue 89): the search of a Herdr 2
//! terminal, whose history only this iPad's own emulator can be asked for,
//! and the highlights on the rows drawn.
//!
//! A row the terminal wrapped is read on into the next one, a wide glyph is
//! one letter, and letter case counts only when the query has a capital.
use crate::{terminal::HIDDEN, terminal_links::SOFT_WRAP};
use sheprd_client::{
    protocol::CellData,
    scrollback::{SearchDirection, TextPoint, TextRange},
};

/// Matches kept of one search; further ones are not counted.
pub(crate) const MAX_FOUND: usize = 100_000;
/// Text of one line, joined from its wrapped rows, that is searched at once.
const MAX_LINE_BYTES: usize = 1024 * 1024;

/// A drawn glyph: where its text starts in the line, and its cells.
struct Glyph {
    byte: usize,
    row: u32,
    col: u16,
    last: u16,
}

pub(crate) struct Matcher {
    query: String,
    exact: bool,
    line: String,
    glyphs: Vec<Glyph>,
    found: Vec<TextRange>,
}

impl Matcher {
    pub(crate) fn new(query: &str) -> Self {
        let exact = query.chars().any(char::is_uppercase);
        Self {
            query: fold(query, exact),
            exact,
            line: String::new(),
            glyphs: Vec::new(),
            found: Vec::new(),
        }
    }

    /// Reads the cells of `row`; rows are given top first.
    pub(crate) fn row(&mut self, row: u32, cells: &[CellData]) {
        for (col, cell) in (0_u16..).zip(cells) {
            if cell.skip || cell.symbol.is_empty() {
                // The second half of a wide glyph belongs to the first.
                if let Some(glyph) = self.glyphs.last_mut().filter(|glyph| glyph.row == row) {
                    glyph.last = col;
                }
                continue;
            }
            self.glyphs.push(Glyph {
                byte: self.line.len(),
                row,
                col,
                last: col,
            });
            self.line.push_str(&fold(shown(cell), self.exact));
        }
        let wrapped = cells.last().is_some_and(|c| c.modifier & SOFT_WRAP != 0);
        if !wrapped || self.line.len() >= MAX_LINE_BYTES {
            self.end_line();
        }
    }

    /// Every match, top first.
    pub(crate) fn finish(mut self) -> Vec<TextRange> {
        self.end_line();
        self.found
    }

    fn end_line(&mut self) {
        let glyph_at = |byte: usize| {
            let after = self.glyphs.partition_point(|glyph| glyph.byte <= byte);
            self.glyphs.get(after.checked_sub(1)?)
        };
        if !self.query.is_empty() {
            let room = MAX_FOUND - self.found.len();
            let matches = self.line.match_indices(self.query.as_str()).take(room);
            self.found.extend(matches.filter_map(|(byte, text)| {
                let (first, last) = (glyph_at(byte)?, glyph_at(byte + text.len() - 1)?);
                Some(TextRange {
                    start: TextPoint {
                        row: first.row,
                        col: first.col,
                    },
                    end: TextPoint {
                        row: last.row,
                        col: last.last,
                    },
                })
            }));
        }
        self.line.clear();
        self.glyphs.clear();
    }
}

/// What a cell shows. Concealed text is a blank, as it is on the screen.
fn shown(cell: &CellData) -> &str {
    if cell.modifier & HIDDEN == 0 {
        &cell.symbol
    } else {
        " "
    }
}

/// The text a row shows, without the blanks after it.
pub(crate) fn text(cells: &[CellData]) -> String {
    let text = cells.iter().filter(|cell| !cell.skip).map(shown);
    text.collect::<String>().trim_end().to_owned()
}

fn fold(text: &str, exact: bool) -> String {
    if exact {
        text.to_owned()
    } else {
        text.to_lowercase()
    }
}

/// The match a search from `origin` goes to: past `previous` when there is
/// one, else past `cursor`, and round the end when nothing is left that way.
pub(crate) fn choose(
    found: &[TextRange],
    direction: SearchDirection,
    previous: Option<TextRange>,
    cursor: TextPoint,
) -> Option<usize> {
    let last = found.len().checked_sub(1)?;
    Some(match direction {
        SearchDirection::Backward => {
            let origin = previous.map_or(cursor, |range| range.start);
            let before = found.partition_point(|range| range.start < origin);
            before.checked_sub(1).unwrap_or(last)
        }
        SearchDirection::Forward => {
            let origin = previous.map_or(cursor, |range| range.end);
            let next = found.partition_point(|range| range.start <= origin);
            if next > last { 0 } else { next }
        }
    })
}

#[cfg(test)]
#[path = "rows_tests.rs"]
mod tests;
