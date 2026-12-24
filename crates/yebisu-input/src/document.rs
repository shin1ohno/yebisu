//! One line of text with a selection and marked text, in UTF-16 offsets as
//! UIKit counts them.
use std::ops::Range;

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Document {
    text: String,
    marked: Option<Range<usize>>,
    selected: Range<usize>,
}

/// A caret movement or a deletion.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    Char,
    Word,
    Line,
}

impl Document {
    pub fn with_text(text: &str) -> Self {
        let mut document = Self::default();
        document.set_text(text);
        document
    }
    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn marked(&self) -> Option<Range<usize>> {
        self.marked.clone()
    }
    pub fn selected(&self) -> Range<usize> {
        self.selected.clone()
    }
    pub fn len(&self) -> usize {
        utf16(&self.text)
    }
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }
    /// The marked text, empty without a composition.
    pub fn marked_text(&self) -> &str {
        self.marked
            .as_ref()
            .and_then(|range| self.slice(range))
            .unwrap_or_default()
    }
    pub fn slice(&self, range: &Range<usize>) -> Option<&str> {
        self.text.get(self.byte(range.start)..self.byte(range.end))
    }
    pub fn set_text(&mut self, text: &str) {
        self.text = text.into();
        self.marked = None;
        let end = self.len();
        self.selected = end..end;
    }

    /// The byte of a UTF-16 offset, rounded down to a character.
    pub fn byte(&self, offset: usize) -> usize {
        let mut count = 0;
        for (index, char) in self.text.char_indices() {
            if count + char.len_utf16() > offset {
                return index;
            }
            count += char.len_utf16();
        }
        self.text.len()
    }
    /// A range inside the text, on character boundaries, with its ends in order.
    pub fn clamp(&self, range: Range<usize>) -> Range<usize> {
        let start = utf16(&self.text[..self.byte(range.start)]);
        let end = utf16(&self.text[..self.byte(range.end.max(range.start))]);
        start..end
    }

    /// Replaces `range`, else the marked text, else the selection.
    pub fn insert(&mut self, range: Option<Range<usize>>, text: &str) {
        self.put(range, text);
        self.marked = None;
    }

    /// As `insert`, and keeps the new text marked. `selected` is relative to it.
    pub fn mark(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
    ) {
        let at = self.put(range, text);
        let len = at.end - at.start;
        self.marked = (len > 0).then(|| at.clone());
        if let Some(selected) = selected {
            let start = at.start + selected.start.min(len);
            let end = at.start + selected.end.max(selected.start).min(len);
            self.selected = self.clamp(start..end);
        }
    }

    /// An edit UIKit makes inside marked text keeps the rest composing.
    /// Returns false when `range` is not strictly inside it.
    pub fn edit_marked(&mut self, range: &Range<usize>, text: &str) -> bool {
        let Some(marked) = self.marked.clone() else {
            return false;
        };
        if range.start > range.end
            || range.start < marked.start
            || range.end > marked.end
            || *range == marked
        {
            return false;
        }
        let at = self.put(Some(range.clone()), text);
        let end = marked.end - (range.end - range.start) + (at.end - at.start);
        self.marked = (end > marked.start).then_some(marked.start..end);
        true
    }

    /// Ends the composition and keeps its text.
    pub fn unmark(&mut self) {
        self.marked = None;
    }
    /// Ends the composition and removes its text.
    pub fn cancel(&mut self) {
        if let Some(marked) = self.marked.take() {
            self.put(Some(marked), "");
        }
    }
    pub fn select(&mut self, range: Range<usize>) {
        self.selected = self.clamp(range);
    }
    pub fn select_all(&mut self) {
        self.selected = 0..self.len();
    }
    pub fn selected_text(&self) -> Option<&str> {
        (!self.selected.is_empty())
            .then(|| self.slice(&self.selected))
            .flatten()
    }

    /// Moves the caret, or one end of the selection with `extend`.
    pub fn step(&mut self, back: bool, step: Step, extend: bool) {
        if !extend && !self.selected.is_empty() && step == Step::Char {
            let at = if back {
                self.selected.start
            } else {
                self.selected.end
            };
            self.selected = at..at;
            return;
        }
        if extend {
            // The far end moves; a selection grows from its start.
            let end = self.reach(self.selected.end, back, step);
            self.selected = if end < self.selected.start {
                end..self.selected.start
            } else {
                self.selected.start..end
            };
            return;
        }
        let from = if back {
            self.selected.start
        } else {
            self.selected.end
        };
        let at = self.reach(from, back, step);
        self.selected = at..at;
    }

    /// Deletes the selection, or what `step` reaches from the caret.
    pub fn delete(&mut self, back: bool, step: Step) -> bool {
        let range = if self.selected.is_empty() {
            let at = self.selected.start;
            let to = self.reach(at, back, step);
            at.min(to)..at.max(to)
        } else {
            self.selected.clone()
        };
        if range.is_empty() {
            return false;
        }
        self.insert(Some(range), "");
        true
    }

    fn reach(&self, from: usize, back: bool, step: Step) -> usize {
        let byte = self.byte(from);
        let (before, after) = (&self.text[..byte], &self.text[byte..]);
        match (step, back) {
            (Step::Line, true) => 0,
            (Step::Line, false) => self.len(),
            (Step::Char, true) => from - before.chars().next_back().map_or(0, char::len_utf16),
            (Step::Char, false) => from + after.chars().next().map_or(0, char::len_utf16),
            (Step::Word, true) => {
                let kept = before
                    .trim_end_matches(|char: char| !char.is_alphanumeric())
                    .trim_end_matches(char::is_alphanumeric);
                utf16(kept)
            }
            (Step::Word, false) => {
                let rest = after
                    .trim_start_matches(|char: char| !char.is_alphanumeric())
                    .trim_start_matches(char::is_alphanumeric);
                self.len() - utf16(rest)
            }
        }
    }

    fn put(&mut self, range: Option<Range<usize>>, text: &str) -> Range<usize> {
        let range = range
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selected.clone());
        let range = self.clamp(range);
        let (start, end) = (self.byte(range.start), self.byte(range.end));
        self.text.replace_range(start..end, text);
        let end = range.start + utf16(text);
        self.selected = end..end;
        range.start..end
    }
}

pub fn utf16(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}
