//! The text a person is writing in a demo terminal: a small editor that
//! moves and deletes by whole characters, as they are seen.
use super::line::{cells, clean};
use unicode_segmentation::UnicodeSegmentation;

/// The most text a draft holds, in bytes.
pub(super) const MAX_DRAFT: usize = 64 << 10;
/// What a person is told when more was pasted.
pub(super) const CUT: &str = "The demo takes 64 KiB; the rest was cut";

/// Text and the place in it where the next character goes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Draft {
    text: String,
    cursor: usize,
    /// Some of what was pasted did not fit.
    pub(super) cut: bool,
}

/// The rows of a draft that are shown.
pub(super) struct Rows {
    pub(super) rows: Vec<String>,
    /// The row of the cursor, and the text left of it there.
    pub(super) row: usize,
    pub(super) before: String,
}

impl Draft {
    /// Whether nothing is written.
    pub(super) fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// What is written.
    pub(super) fn text(&self) -> &str {
        &self.text
    }

    /// Everything written, leaving the draft empty.
    pub(super) fn take(&mut self) -> String {
        std::mem::take(self).text
    }

    /// Writes `text` in place of the draft.
    pub(super) fn set(&mut self, text: &str) {
        *self = Self::default();
        self.insert(text);
    }

    /// Writes `text` at the cursor, as much of it as fits.
    pub(super) fn insert(&mut self, text: &str) {
        let (text, cut) = clean(text, MAX_DRAFT.saturating_sub(self.text.len()));
        self.text.insert_str(self.cursor, &text);
        self.cursor += text.len();
        self.cut |= cut;
    }

    fn previous(&self) -> usize {
        let mut before = self.text[..self.cursor].grapheme_indices(true);
        before.next_back().map_or(0, |(at, _)| at)
    }

    fn next(&self) -> usize {
        let after = self.text[self.cursor..].graphemes(true).next();
        self.cursor + after.map_or(0, str::len)
    }

    /// The start of the line the cursor is in.
    fn line_start(&self) -> usize {
        self.text[..self.cursor].rfind('\n').map_or(0, |at| at + 1)
    }

    fn line_end(&self) -> usize {
        let end = self.text[self.cursor..].find('\n');
        end.map_or(self.text.len(), |at| self.cursor + at)
    }

    fn remove(&mut self, from: usize, to: usize) {
        self.text.replace_range(from..to, "");
        self.cursor = from;
        self.cut &= !self.text.is_empty();
    }

    pub(super) fn backspace(&mut self) {
        self.remove(self.previous(), self.cursor);
    }

    pub(super) fn delete(&mut self) {
        self.remove(self.cursor, self.next());
    }

    /// Ctrl-U: deletes to the start of the line.
    pub(super) fn delete_line(&mut self) {
        self.remove(self.line_start(), self.cursor);
    }

    /// Ctrl-K: deletes to the end of the line.
    pub(super) fn delete_rest(&mut self) {
        self.remove(self.cursor, self.line_end());
    }

    /// Ctrl-W: deletes the word before the cursor.
    pub(super) fn delete_word(&mut self) {
        let before = self.text[..self.cursor].trim_end();
        let from = before
            .char_indices()
            .rev()
            .find(|(_, c)| c.is_whitespace())
            .map_or(0, |(at, c)| at + c.len_utf8());
        self.remove(from, self.cursor);
    }

    pub(super) fn left(&mut self) {
        self.cursor = self.previous();
    }

    pub(super) fn right(&mut self) {
        self.cursor = self.next();
    }

    pub(super) fn home(&mut self) {
        self.cursor = self.line_start();
    }

    pub(super) fn end(&mut self) {
        self.cursor = self.line_end();
    }

    /// The draft in rows of `width` cells: at most `most` of them, always
    /// with the cursor's. Rows break here, not in the terminal, so a redraw
    /// knows how many there are.
    pub(super) fn rows(&self, width: usize, most: usize) -> Rows {
        let mut rows = Vec::new();
        let (mut row, mut used) = (String::new(), 0);
        let mut cursor = None;
        for (at, grapheme) in self.text.grapheme_indices(true) {
            let newline = grapheme == "\n";
            let wide = cells(grapheme);
            let (piece, wide) = if wide > width {
                ("…", 1)
            } else {
                (grapheme, wide)
            };
            if !newline && used + wide > width && !row.is_empty() {
                rows.push(std::mem::take(&mut row));
                used = 0;
            }
            if cursor.is_none() && at >= self.cursor {
                cursor = Some((rows.len(), row.clone()));
            }
            if newline {
                rows.push(std::mem::take(&mut row));
                used = 0;
            } else {
                row.push_str(piece);
                used += wide;
            }
        }
        let (at, before) = cursor.unwrap_or_else(|| (rows.len(), row.clone()));
        rows.push(row);
        let first = (at + 1).saturating_sub(most.max(1));
        rows.drain(..first);
        rows.truncate(most.max(1));
        Rows {
            rows,
            row: at - first,
            before,
        }
    }
}
