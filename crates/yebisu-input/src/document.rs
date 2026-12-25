//! One line of text with a selection and marked text, in UTF-16 offsets as
//! UIKit counts them.
//!
//! What a person selects, passes or deletes are whole characters as they see
//! them (extended grapheme clusters). What an input source replaces or marks
//! is taken as it says, but a surrogate pair is never split. An offset can be
//! anything: behind the text is its end.
use std::ops::Range;

use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation};

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Document {
    text: String,
    selected: Range<usize>,
    /// The caret is at the start of the selection: Shift-Left made it.
    reversed: bool,
    composition: Option<Box<Composition>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Composition {
    marked: Range<usize>,
    /// The text and the selection it began in.
    text: String,
    selected: Range<usize>,
    reversed: bool,
}

/// A caret movement or a deletion.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    Char,
    Word,
    Line,
}

/// What a word is made of: it ends where the kind changes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Between words: a blank, a sign.
    Between,
    Kanji,
    Hiragana,
    Katakana,
    Emoji,
    /// Every other script, and digits.
    Letters,
}

impl Kind {
    /// The kind of one character as a person sees it. `before` is the kind of
    /// the one before it.
    fn of(cluster: &str, before: Self) -> Self {
        let Some(char) = cluster.chars().next() else {
            return Self::Between;
        };
        match char {
            // Emoji, and the pictures next to them in Unicode.
            '\u{231a}'
            | '\u{231b}'
            | '\u{23e9}'..='\u{23f3}'
            | '\u{25fd}'
            | '\u{25fe}'
            | '\u{2600}'..='\u{27bf}'
            | '\u{2b1b}'
            | '\u{2b1c}'
            | '\u{2b50}'
            | '\u{2b55}'
            | '\u{1f000}'..='\u{1faff}' => Self::Emoji,
            // Another character that is shown as one, such as a keycap.
            _ if cluster.contains(['\u{fe0f}', '\u{20e3}']) => Self::Emoji,
            // The long vowel sign belongs to either kana.
            '\u{30fc}' | '\u{ff70}' if matches!(before, Self::Hiragana | Self::Katakana) => before,
            _ if !char.is_alphanumeric() => Self::Between,
            '\u{3040}'..='\u{309f}' => Self::Hiragana,
            '\u{30a0}'..='\u{30ff}' | '\u{31f0}'..='\u{31ff}' | '\u{ff66}'..='\u{ff9f}' => {
                Self::Katakana
            }
            '\u{3005}'..='\u{3007}'
            | '\u{3400}'..='\u{4dbf}'
            | '\u{4e00}'..='\u{9fff}'
            | '\u{f900}'..='\u{faff}'
            | '\u{20000}'..='\u{3ffff}' => Self::Kanji,
            _ => Self::Letters,
        }
    }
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
    /// The text without the composition: as it was before that began.
    pub fn settled_text(&self) -> &str {
        self.composition
            .as_ref()
            .map_or(&self.text, |composition| &composition.text)
    }
    pub fn marked(&self) -> Option<Range<usize>> {
        self.composition
            .as_ref()
            .map(|composition| composition.marked.clone())
    }
    pub fn selected(&self) -> Range<usize> {
        self.selected.clone()
    }
    /// Whether the caret is at the start of the selection.
    pub fn reversed(&self) -> bool {
        self.reversed
    }
    pub fn len(&self) -> usize {
        utf16(&self.text)
    }
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }
    /// The marked text, empty without a composition.
    pub fn marked_text(&self) -> &str {
        self.marked()
            .and_then(|range| self.slice(&range))
            .unwrap_or_default()
    }
    pub fn slice(&self, range: &Range<usize>) -> Option<&str> {
        self.text.get(self.byte(range.start)..self.byte(range.end))
    }
    pub fn set_text(&mut self, text: &str) {
        self.text = text.into();
        self.composition = None;
        let end = self.len();
        self.place(end..end);
    }
    fn place(&mut self, selected: Range<usize>) {
        self.selected = selected;
        self.reversed = false;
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
    fn offset(&self, byte: usize) -> usize {
        self.text.get(..byte).map_or_else(|| self.len(), utf16)
    }
    /// A range inside the text with its ends in order. A surrogate pair it
    /// has a part of is in it, unless it is empty.
    pub fn clamp(&self, range: Range<usize>) -> Range<usize> {
        let (start, end) = (range.start.min(range.end), range.start.max(range.end));
        let from = self.offset(self.byte(start));
        if start == end {
            return from..from;
        }
        let to = self.offset(self.byte(end));
        // Rounded down, and not because the text ends there: half a pair.
        let half = to < end && to < self.len();
        from..if half { to + 2 } else { to }
    }
    /// As `clamp`, for the characters a person sees. While something is
    /// composed the input source counts, and it may count otherwise.
    fn seen(&self, range: Range<usize>) -> Range<usize> {
        let range = self.clamp(range);
        if self.composition.is_some() {
            return range;
        }
        let (start, end) = (self.byte(range.start), self.byte(range.end));
        let start = if self.splits(start) {
            self.before(start)
        } else {
            start
        };
        let end = if range.is_empty() {
            start
        } else if self.splits(end) {
            self.after(end)
        } else {
            end
        };
        self.offset(start)..self.offset(end)
    }

    // The cursor has the whole text, so it never asks for more of it.
    fn cursor(&self, byte: usize) -> GraphemeCursor {
        GraphemeCursor::new(byte, self.text.len(), true)
    }
    /// Whether `byte` is inside a character as a person sees it.
    fn splits(&self, byte: usize) -> bool {
        self.cursor(byte).is_boundary(&self.text, 0) == Ok(false)
    }
    /// Where the character before `byte` begins.
    fn before(&self, byte: usize) -> usize {
        let start = self.cursor(byte).prev_boundary(&self.text, 0);
        start.ok().flatten().unwrap_or(0)
    }
    /// Where the character at `byte` ends.
    fn after(&self, byte: usize) -> usize {
        let end = self.cursor(byte).next_boundary(&self.text, 0);
        end.ok().flatten().unwrap_or(self.text.len())
    }

    /// Replaces `range`, else the marked text, else the selection. That ends
    /// a composition.
    pub fn insert(&mut self, range: Option<Range<usize>>, text: &str) {
        let range = match range {
            // UIKit may name only the last part of what a Delete is to take.
            Some(range) if text.is_empty() => Some(self.seen(range)),
            range => range,
        };
        self.put(range, text);
        self.unmark();
    }

    /// As `insert`, and keeps the new text marked. `selected` is relative to it.
    pub fn mark(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
    ) {
        let begun = self.composition.clone().unwrap_or_else(|| {
            Box::new(Composition {
                marked: 0..0,
                text: self.text.clone(),
                selected: self.selected.clone(),
                reversed: self.reversed,
            })
        });
        let at = self.put(range, text);
        let len = at.end - at.start;
        if len == 0 {
            self.unmark();
            return;
        }
        self.composition = Some(Box::new(Composition {
            marked: at.clone(),
            ..*begun
        }));
        if let Some(selected) = selected {
            let start = at.start + selected.start.min(len);
            let end = at.start + selected.end.min(len);
            let selected = self.clamp(start..end);
            self.place(selected);
        }
    }

    /// An edit UIKit makes inside marked text keeps the rest composing.
    /// Returns false when `range` is not strictly inside it.
    pub fn edit_marked(&mut self, range: &Range<usize>, text: &str) -> bool {
        let Some(marked) = self.marked() else {
            return false;
        };
        if range.start > range.end || range.start < marked.start || range.end > marked.end {
            return false;
        }
        let range = self.clamp(range.clone());
        if range == marked {
            return false;
        }
        let at = self.put(Some(range.clone()), text);
        let end = marked.end - range.end + at.end;
        if let Some(composition) = &mut self.composition {
            composition.marked = marked.start..end;
        }
        true
    }

    /// Ends the composition and keeps its text. A caret inside a character,
    /// such as one before an accent that was alone until now, goes behind it.
    pub fn unmark(&mut self) {
        self.composition = None;
        let caret = self.byte(self.selected.end);
        if self.selected.is_empty() && self.splits(caret) {
            let end = self.offset(self.after(caret));
            self.place(end..end);
        } else {
            self.selected = self.seen(self.selected.clone());
        }
    }
    /// Ends the composition and removes its text, as Escape does. What it
    /// replaced is gone.
    pub fn cancel(&mut self) {
        if let Some(marked) = self.marked() {
            self.put(Some(marked), "");
            self.unmark();
        }
    }
    /// The composition is refused: everything is as it was before it.
    pub fn give_back(&mut self) {
        if let Some(composition) = self.composition.take() {
            self.text = composition.text;
            self.selected = composition.selected;
            self.reversed = composition.reversed;
        }
    }

    /// With its ends in the wrong order, the caret is at the start.
    pub fn select(&mut self, range: Range<usize>) {
        let back = range.start > range.end;
        self.selected = self.seen(range);
        self.reversed = back && !self.selected.is_empty();
    }
    pub fn select_all(&mut self) {
        self.place(0..self.len());
    }

    /// Where each character of the text begins, and its kind.
    fn kinds(&self) -> Vec<(usize, Kind)> {
        let mut kind = Kind::Between;
        self.text
            .grapheme_indices(true)
            .map(|(at, cluster)| {
                kind = Kind::of(cluster, kind);
                (at, kind)
            })
            .collect()
    }
    /// The word around `at`, or the character there if it is in none. Between
    /// two words it is the second one.
    pub fn word_at(&self, at: usize) -> Range<usize> {
        let byte = self.byte(self.seen(at..at).start);
        let kinds = self.kinds();
        let (before, after) = kinds.split_at(kinds.partition_point(|(at, _)| *at < byte));
        let mut near = after.first().into_iter().chain(before.last());
        let (start, end) = match near.find(|(_, kind)| *kind != Kind::Between) {
            None => (byte, self.after(byte)),
            Some((_, kind)) => {
                let same = |one: &&(usize, Kind)| one.1 == *kind;
                let start = before.iter().rev().take_while(same).last();
                let end = after.iter().find(|one| !same(one));
                (
                    start.map_or(byte, |(at, _)| *at),
                    end.map_or(self.text.len(), |(at, _)| *at),
                )
            }
        };
        self.offset(start)..self.offset(end)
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
            self.place(at..at);
            return;
        }
        if extend {
            // The caret moves; the other end stays where the selection began.
            let Range { start, end } = self.selected;
            let (caret, fixed) = if self.reversed {
                (start, end)
            } else {
                (end, start)
            };
            let caret = self.reach(caret, back, step);
            self.selected = caret.min(fixed)..caret.max(fixed);
            self.reversed = caret < fixed;
            return;
        }
        let from = if back {
            self.selected.start
        } else {
            self.selected.end
        };
        let at = self.reach(from, back, step);
        self.place(at..at);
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
        self.offset(match (step, back) {
            (Step::Line, true) => 0,
            (Step::Line, false) => self.text.len(),
            (Step::Char, true) => self.before(byte),
            (Step::Char, false) => self.after(byte),
            (Step::Word, _) => self.word(byte, back),
        })
    }

    /// The far end of the next word, with what is between on the way to it.
    fn word(&self, byte: usize, back: bool) -> usize {
        let between = |one: &&(usize, Kind)| one.1 == Kind::Between;
        // The rest of a character that a composition's caret is in counts.
        let byte = if !back && self.splits(byte) {
            self.before(byte)
        } else {
            byte
        };
        let kinds = self.kinds();
        let (before, after) = kinds.split_at(kinds.partition_point(|(at, _)| *at < byte));
        if back {
            let mut word = before.iter().rev().skip_while(between).peekable();
            let kind = word.peek().map(|(_, kind)| *kind);
            word.take_while(|(_, other)| Some(*other) == kind)
                .last()
                .map_or(0, |(at, _)| *at)
        } else {
            let mut word = after.iter().skip_while(between).peekable();
            let kind = word.peek().map(|(_, kind)| *kind);
            word.find(|(_, other)| Some(*other) != kind)
                .map_or(self.text.len(), |(at, _)| *at)
        }
    }

    fn put(&mut self, range: Option<Range<usize>>, text: &str) -> Range<usize> {
        let range = range
            .or_else(|| self.marked())
            .unwrap_or_else(|| self.selected.clone());
        let range = self.clamp(range);
        let (start, end) = (self.byte(range.start), self.byte(range.end));
        self.text.replace_range(start..end, text);
        let end = range.start + utf16(text);
        self.place(end..end);
        range.start..end
    }
}

pub fn utf16(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}
