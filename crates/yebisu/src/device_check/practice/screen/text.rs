//! Reading a pane's text back: Herdr 1's search over the history and its
//! answer to where a pressed address ends.
use super::{Screen, side};
use alacritty_terminal::{
    grid::Dimensions,
    index::{Column, Line},
    term::cell::Flags,
};
use sheprd_client::scrollback::{TextPoint, TextRange};

/// One character and the columns it takes.
struct Glyph {
    c: char,
    line: i32,
    column: u16,
    wide: bool,
}

impl Screen {
    fn glyphs(&self, line: i32) -> Vec<Glyph> {
        let row = &self.term.grid()[Line(line)];
        (0..self.term.columns())
            .map(|column| (column, &row[Column(column)]))
            .filter(|(_, cell)| {
                !cell
                    .flags
                    .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
            })
            .map(|(column, cell)| Glyph {
                c: cell.c,
                line,
                column: side(column),
                wide: cell.flags.contains(Flags::WIDE_CHAR),
            })
            .collect()
    }

    fn wraps(&self, line: i32) -> bool {
        let last = Column(self.term.columns() - 1);
        self.term.grid()[Line(line)][last]
            .flags
            .contains(Flags::WRAPLINE)
    }

    fn lines(&self) -> std::ops::Range<i32> {
        let count = |lines: usize| i32::try_from(lines).unwrap_or(0);
        -count(self.history())..count(self.term.screen_lines())
    }

    /// The lowest row of the view that shows `text`.
    pub(in super::super) fn row_of(&self, text: &str) -> Option<u16> {
        let top = i64::try_from(self.history().saturating_sub(self.offset())).ok()?;
        let found = self.search(text);
        let mut rows = found.iter().rev().filter_map(|range| {
            let row = i64::from(range.start.row) - top;
            u16::try_from(row).ok().filter(|row| *row < self.rows())
        });
        rows.next()
    }

    /// Where the lines of `text` stand one below the other in the view, each
    /// from the column `indent` on, and wrapped where the pane ends. The lowest
    /// place counts: it was printed last.
    pub(in super::super) fn find(&self, text: &str, indent: u16) -> Option<(u16, u16)> {
        let blank = " ".repeat(usize::from(indent));
        let lines = text.trim_end_matches('\n').split('\n');
        let wanted: Vec<String> = lines.map(|line| format!("{blank}{line}")).collect();
        let top = -i32::try_from(self.offset()).unwrap_or(0);
        let end = top + i32::from(self.rows());
        (top..end).rev().find_map(|first| {
            // A line that goes on from the row before does not begin here.
            if first > self.lines().start && self.wraps(first - 1) {
                return None;
            }
            let mut line = first;
            for wanted in &wanted {
                let mut found = String::new();
                loop {
                    if line >= end {
                        return None;
                    }
                    self.row_text(line, &mut found);
                    line += 1;
                    if !self.wraps(line - 1) {
                        break;
                    }
                }
                if found.trim_end() != wanted.trim_end() {
                    return None;
                }
            }
            Some((u16::try_from(first - top).ok()?, indent))
        })
    }

    /// Adds the characters of a row, with what belongs to them.
    fn row_text(&self, line: i32, text: &mut String) {
        let row = &self.term.grid()[Line(line)];
        let spacers = Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER;
        for column in 0..self.term.columns() {
            let cell = &row[Column(column)];
            if !cell.flags.intersects(spacers) {
                super::push(text, cell);
            }
        }
    }

    /// The text of every line, the history first, without trailing blanks.
    #[cfg(test)]
    pub(in super::super) fn text(&self) -> Vec<String> {
        self.lines()
            .map(|line| {
                let text: String = self.glyphs(line).iter().map(|glyph| glyph.c).collect();
                text.trim_end().to_owned()
            })
            .collect()
    }

    /// Every place `query` appears within one row, from the top of the history.
    pub(in super::super) fn search(&self, query: &str) -> Vec<TextRange> {
        let query: Vec<char> = query.chars().collect();
        if query.is_empty() {
            return Vec::new();
        }
        let first = self.lines().start;
        self.lines()
            .flat_map(|line| {
                let glyphs = self.glyphs(line);
                let row = u32::try_from(line - first).unwrap_or(0);
                let found = glyphs.windows(query.len()).filter_map(|window| {
                    let same = window.iter().zip(&query).all(|(glyph, c)| glyph.c == *c);
                    let (start, end) = (window.first()?, window.last()?);
                    same.then(|| TextRange {
                        start: TextPoint {
                            row,
                            col: start.column,
                        },
                        end: TextPoint {
                            row,
                            col: end.column + u16::from(end.wide),
                        },
                    })
                });
                found.collect::<Vec<_>>()
            })
            .collect()
    }

    /// The cells of the web address at a cell of the view, as (row, first
    /// column, last column), over every row the terminal wrapped it into.
    pub(in super::super) fn address_at(&self, row: u16, column: u16) -> Vec<(u16, u16, u16)> {
        let top = -i32::try_from(self.offset()).unwrap_or(0);
        let pressed = top + i32::from(row);
        let all = self.lines();
        if !all.contains(&pressed) {
            return Vec::new();
        }
        let (mut first, mut last) = (pressed, pressed);
        while first > all.start && self.wraps(first - 1) {
            first -= 1;
        }
        while last + 1 < all.end && self.wraps(last) {
            last += 1;
        }
        let glyphs: Vec<Glyph> = (first..=last).flat_map(|line| self.glyphs(line)).collect();
        let part = |glyph: &Glyph| glyph.c.is_ascii_graphic() && !"<>\"`".contains(glyph.c);
        let Some(at) = glyphs
            .iter()
            .position(|glyph| glyph.line == pressed && glyph.column == column && part(glyph))
        else {
            return Vec::new();
        };
        let start = glyphs[..at].iter().rposition(|glyph| !part(glyph));
        let mut start = start.map_or(0, |blank| blank + 1);
        let end = glyphs[at..].iter().position(|glyph| !part(glyph));
        let mut end = end.map_or(glyphs.len(), |blank| at + blank);
        let word: String = glyphs[start..end].iter().map(|glyph| glyph.c).collect();
        let Some(scheme) = ["https://", "http://"].iter().find_map(|s| word.find(s)) else {
            return Vec::new();
        };
        start += scheme;
        // Punctuation after an address belongs to the sentence.
        while end > start && ".,;:!?)]}'".contains(glyphs[end - 1].c) {
            end -= 1;
        }
        if !(start..end).contains(&at) {
            return Vec::new();
        }
        let mut regions: Vec<(u16, u16, u16)> = Vec::new();
        for glyph in &glyphs[start..end] {
            let Ok(row) = u16::try_from(glyph.line - top) else {
                continue;
            };
            match regions.last_mut() {
                Some(region) if region.0 == row => region.2 = glyph.column,
                _ if row < self.rows() => regions.push((row, glyph.column, glyph.column)),
                _ => {}
            }
        }
        regions
    }
}
