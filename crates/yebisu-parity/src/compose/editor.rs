//! The message's text, with UTF-16 offsets as UIKit and browsers count them.
use super::{
    MAX_TEXT_BYTES, clean,
    clean::keeps_some,
    history::{Cause, History},
    joiner,
};
use crate::{Error, Result};
use std::ops::Range;
use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation};

/// A key that edits or moves, and is not text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditKey {
    /// Removes the selection or the character before the caret.
    Backspace,
    /// Removes the selection or the character after the caret.
    Delete,
    /// Moves one visible character back.
    Left,
    /// Moves one visible character forward.
    Right,
    /// Moves to the start of the line.
    Home,
    /// Moves to the end of the line.
    End,
    /// Moves to the start of the word before the caret.
    WordLeft,
    /// Moves to the end of the word after the caret.
    WordRight,
    /// Moves to the start of the text.
    Top,
    /// Moves to the end of the text.
    Bottom,
    /// Removes the selection or the word before the caret.
    RemoveWord,
    /// Removes the selection or the line before the caret.
    RemoveLine,
    /// Control-A: moves to the start of the line where the selection starts.
    LineStart,
    /// Control-E: moves to the end of the line where the selection ends.
    LineEnd,
    /// Control-W: removes the selection, or back to a blank as a shell does.
    RemoveShellWord,
    /// Control-U: removes the selection or the line before the caret, and at
    /// the start of a line nothing.
    RemoveToLineStart,
    /// Control-K: removes the selection or the rest of the line, and at the
    /// end of a line its break.
    RemoveToLineEnd,
}

impl EditKey {
    /// True for a key that removes text.
    pub(super) fn removes(self) -> bool {
        matches!(
            self,
            Self::Backspace
                | Self::Delete
                | Self::RemoveWord
                | Self::RemoveLine
                | Self::RemoveShellWord
                | Self::RemoveToLineStart
                | Self::RemoveToLineEnd
        )
    }
}

/// A text buffer with a selection, marked text of an IME and dictated text.
///
/// Every offset is in UTF-16 units and is never inside a character. Marked
/// text and dictated text never exist together, and the selection is never
/// outside the marked text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Editor {
    text: String,
    marked: Option<Range<usize>>,
    selected: Range<usize>,
    reversed: bool,
    /// Can be empty while the recognizer takes back its first words.
    provisional: Option<Range<usize>>,
    history: History,
}

/// One replacement, in UTF-16 units.
struct Change {
    start: usize,
    old_end: usize,
    new_end: usize,
}

impl Change {
    /// Where an offset is after this change.
    fn moved(&self, at: usize) -> usize {
        if at <= self.start {
            at
        } else if at >= self.old_end {
            at - self.old_end + self.new_end
        } else {
            at.min(self.new_end)
        }
    }

    /// True when this change does not touch the marked text.
    fn is_beside(&self, mark: &Range<usize>) -> bool {
        self.old_end <= mark.start || self.start >= mark.end
    }

    /// Marked text after this change, or `None` when the change ends it.
    fn moved_mark(&self, mark: &Range<usize>) -> Option<Range<usize>> {
        let shifted = |at: usize| at - self.old_end + self.new_end;
        let kept = if *mark == (self.start..self.old_end) {
            return None;
        } else if self.start >= mark.end {
            mark.clone()
        } else if self.old_end <= mark.start {
            shifted(mark.start)..shifted(mark.end)
        } else if mark.start <= self.start && self.old_end <= mark.end {
            mark.start..shifted(mark.end)
        } else {
            return None;
        };
        (!kept.is_empty()).then_some(kept)
    }
}

fn units(text: &str) -> usize {
    text.encode_utf16().count()
}

/// Cleans text from outside, and refuses it first when it is much too long.
fn admit(text: &str) -> Result<String> {
    // CR LF is two bytes for one, so clean text can be half as long.
    if text.len() / 2 > MAX_TEXT_BYTES {
        return Err(too_large());
    }
    Ok(clean(text))
}

fn too_large() -> Error {
    Error::TooLarge {
        what: "the text",
        limit: MAX_TEXT_BYTES,
    }
}

impl Editor {
    /// An editor that begins with `text`: Undo does not go back before it.
    pub fn with_text(text: &str) -> Result<Self> {
        let mut editor = Self::default();
        editor.replace(None, text)?;
        editor.history = History::default();
        Ok(editor)
    }

    /// The whole text, with marked and dictated text in it.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The length of the text in UTF-16 units.
    pub fn len_utf16(&self) -> usize {
        units(&self.text)
    }

    /// The text the IME still composes.
    pub fn marked(&self) -> Option<Range<usize>> {
        self.marked.clone()
    }

    /// The selection; an empty range is the caret.
    pub fn selected(&self) -> Range<usize> {
        self.selected.clone()
    }

    /// True when the moving end of the selection is its start.
    pub fn reversed(&self) -> bool {
        self.reversed
    }

    /// The dictated text that the next result replaces.
    pub fn provisional(&self) -> Option<Range<usize>> {
        self.provisional.clone().filter(|span| !span.is_empty())
    }

    /// The selected text, for Copy and Cut.
    pub fn selected_text(&self) -> &str {
        &self.text[self.bytes(&self.selected)]
    }

    /// The text in `range`, and the range after it is put on characters.
    pub fn text_in(&self, range: &Range<usize>) -> (Range<usize>, &str) {
        let bytes = self.bytes(range);
        (
            self.offset(bytes.start)..self.offset(bytes.end),
            &self.text[bytes],
        )
    }

    /// Puts plain text in `range`, or in place of the marked text or the
    /// selection. This is typing and the commit of an IME. Text with only
    /// control characters changes nothing.
    pub fn replace(&mut self, range: Option<Range<usize>>, text: &str) -> Result<()> {
        let one = text.chars().nth(1).is_none();
        let caret = self.bytes(&self.place(range.clone())).is_empty();
        let cause = match self.marked {
            Some(_) => Cause::More,
            None if one && caret => Cause::Typed,
            None => Cause::Whole,
        };
        self.put(range, text, cause)
    }

    fn put(&mut self, range: Option<Range<usize>>, text: &str, cause: Cause) -> Result<()> {
        if !self.changes(range.as_ref(), text) {
            return Ok(());
        }
        let new = admit(text)?;
        let change = self.apply(self.bytes(&self.place(range)), &new, cause)?;
        self.provisional = None;
        match self.marked.take() {
            // The IME goes on: the caret stays in its text.
            Some(mark) if change.is_beside(&mark) => {
                let mark = change.moved_mark(&mark);
                if let Some(mark) = &mark {
                    let inside = |at| change.moved(at).clamp(mark.start, mark.end);
                    self.selected = inside(self.selected.start)..inside(self.selected.end);
                }
                self.marked = mark;
            }
            mark => {
                self.marked = mark.and_then(|mark| change.moved_mark(&mark));
                self.caret(change.new_end);
            }
        }
        Ok(())
    }

    /// Puts text that the IME still composes in `range`, or in place of the
    /// marked text or the selection. `selected` is relative to `text`.
    pub fn mark(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
    ) -> Result<()> {
        if !text.is_empty() && !keeps_some(text) {
            return Ok(());
        }
        let new = admit(text)?;
        let cause = match self.marked {
            Some(_) => Cause::More,
            None => Cause::Whole,
        };
        let change = self.apply(self.bytes(&self.place(range)), &new, cause)?;
        self.marked = (change.start < change.new_end).then_some(change.start..change.new_end);
        self.provisional = None;
        self.caret(change.new_end);
        if let Some(selected) = selected {
            let inside = |at: usize| (change.start + cleaned_offset(text, at)).min(change.new_end);
            self.selected = inside(selected.start)..inside(selected.end.max(selected.start));
        }
        Ok(())
    }

    /// Makes the marked text plain text.
    pub fn unmark(&mut self) {
        self.marked = None;
    }

    /// Puts pasted text in place of the selection, or after the marked text,
    /// which becomes plain text. An empty clipboard changes nothing.
    pub fn paste(&mut self, text: &str) -> Result<()> {
        if !keeps_some(text) {
            return Ok(());
        }
        let range = match &self.marked {
            Some(mark) => mark.end..mark.end,
            None => self.selected.clone(),
        };
        let marked = self.marked.take();
        let pasted = self.put(Some(range), text, Cause::Whole);
        if pasted.is_err() {
            self.marked = marked;
        }
        pasted
    }

    /// True when text for `range` would change the text.
    pub fn changes(&self, range: Option<&Range<usize>>, text: &str) -> bool {
        if text.is_empty() {
            !self.bytes(&self.place(range.cloned())).is_empty()
        } else {
            keeps_some(text)
        }
    }

    /// Selects `range`. Marked text that the selection leaves becomes plain
    /// text, so the next key cannot replace it.
    pub fn select(&mut self, range: Range<usize>, reversed: bool) {
        self.select_bytes(self.bytes(&range), reversed);
    }

    /// Selects the whole text.
    pub fn select_all(&mut self) {
        self.select_bytes(0..self.text.len(), false);
    }

    /// What Control with the key `key` and nothing else does, as in shells and
    /// Apple's text views: A E B F move, H D W U K remove. `None` for another
    /// key, and while the IME composes: the chords are its keys then.
    pub fn control_key(&self, key: &str) -> Option<EditKey> {
        if self.marked.is_some() {
            return None;
        }
        Some(match key {
            "a" => EditKey::LineStart,
            "e" => EditKey::LineEnd,
            "b" => EditKey::Left,
            "f" => EditKey::Right,
            "h" => EditKey::Backspace,
            "d" => EditKey::Delete,
            "w" => EditKey::RemoveShellWord,
            "u" => EditKey::RemoveToLineStart,
            "k" => EditKey::RemoveToLineEnd,
            _ => return None,
        })
    }

    /// Does one key; `extend` (Shift) moves only one end of the selection.
    pub fn key(&mut self, key: EditKey, extend: bool) {
        let selected = self.bytes(&self.selected);
        let caret = selected.is_empty();
        let (head, anchor) = if self.reversed {
            (selected.start, selected.end)
        } else {
            (selected.end, selected.start)
        };
        let to = match key {
            EditKey::Backspace if caret => {
                return self.remove(self.before(head)..head, Cause::Removed);
            }
            EditKey::Delete if caret => {
                return self.remove(head..self.after(head), Cause::Removed);
            }
            // A word or a line that goes is a step of its own for Undo.
            EditKey::RemoveWord if caret => {
                return self.remove(self.word_before(head)..head, Cause::Whole);
            }
            // At the start of a line, this joins it to the line before.
            EditKey::RemoveLine if caret => {
                let start = self.line_start(head).min(self.before(head));
                return self.remove(start..head, Cause::Whole);
            }
            EditKey::RemoveShellWord if caret => {
                return self.remove(self.shell_word_before(head)..head, Cause::Whole);
            }
            EditKey::RemoveToLineStart if caret => {
                return self.remove(self.line_start(head)..head, Cause::Whole);
            }
            EditKey::RemoveToLineEnd if caret => {
                let end = self.line_end(head);
                let end = if end == head { self.after(head) } else { end };
                return self.remove(head..end, Cause::Whole);
            }
            key if key.removes() => return self.remove(selected, Cause::Removed),
            EditKey::Left if !caret && !extend => selected.start,
            EditKey::Right if !caret && !extend => selected.end,
            EditKey::Left => self.before(head),
            EditKey::Right => self.after(head),
            EditKey::Home => self.line_start(head),
            EditKey::LineStart => self.line_start(selected.start),
            EditKey::LineEnd => self.line_end(selected.end),
            EditKey::WordLeft => self.word_before(head),
            EditKey::WordRight => self.word_after(head),
            EditKey::Top => 0,
            EditKey::Bottom => self.text.len(),
            // The keys that remove text returned above.
            _ => self.line_end(head),
        };
        if extend {
            self.select_bytes(to.min(anchor)..to.max(anchor), to < anchor);
        } else {
            self.select_bytes(to..to, false);
        }
    }

    /// Shows what the recognizer heard, in place of its last result.
    ///
    /// The first result goes after the selection or the marked text, so
    /// dictation never replaces what the person typed.
    pub fn set_provisional(&mut self, text: &str) -> Result<()> {
        let words = admit(text)?;
        if words.is_empty() && self.provisional.is_none() {
            return Ok(());
        }
        let first = match &self.marked {
            Some(mark) => mark.end,
            None => self.selected.end,
        };
        let span = self.provisional.clone().unwrap_or(first..first);
        let follows = self.provisional.is_none() || self.selected == (span.end..span.end);
        let bytes = self.bytes(&span);
        let new = if words.is_empty() {
            words
        } else {
            let before = self.text[..bytes.start].chars().next_back();
            let after = self.text[bytes.end..].chars().next();
            format!(
                "{}{words}{}",
                joiner(before, words.chars().next()),
                joiner(words.chars().next_back(), after)
            )
        };
        let cause = match self.provisional {
            Some(_) => Cause::More,
            None => Cause::Whole,
        };
        let change = self.apply(bytes, &new, cause)?;
        self.marked = None;
        self.provisional = Some(change.start..change.new_end);
        if follows {
            self.caret(change.new_end);
        } else {
            self.selected = change.moved(self.selected.start)..change.moved(self.selected.end);
            self.reversed &= !self.selected.is_empty();
        }
        Ok(())
    }

    /// Makes the dictated text plain text.
    pub fn settle_provisional(&mut self) {
        self.provisional = None;
    }

    /// Takes the last change back; false when there is none. A word that was
    /// typed, a composition of an IME and a dictation are one change each.
    /// While the IME composes, its keys are its own and nothing changes.
    pub fn undo(&mut self) -> bool {
        if self.marked.is_some() {
            return false;
        }
        let Some((selected, reversed)) = self.history.undo(&mut self.text) else {
            return false;
        };
        self.provisional = None;
        (self.selected, self.reversed) = (selected, reversed);
        true
    }

    /// Makes the change again that `undo` took back last; false when there is
    /// none, or when the text was changed since.
    pub fn redo(&mut self) -> bool {
        if self.marked.is_some() {
            return false;
        }
        let Some(end) = self.history.redo(&mut self.text) else {
            return false;
        };
        self.provisional = None;
        self.caret(self.offset(end));
        true
    }

    /// Where this text is among the changes: smaller after `undo`.
    pub(super) fn position(&self) -> u64 {
        self.history.position()
    }

    /// Where text without a range goes.
    fn place(&self, range: Option<Range<usize>>) -> Range<usize> {
        range
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selected.clone())
    }

    /// Replaces bytes of the text, or changes nothing when it gets too long.
    fn apply(&mut self, bytes: Range<usize>, new: &str, cause: Cause) -> Result<Change> {
        if self.text.len() - bytes.len() + new.len() > MAX_TEXT_BYTES {
            return Err(too_large());
        }
        let selected = (self.selected.clone(), self.reversed);
        self.history
            .record(&self.text, bytes.clone(), new, cause, selected);
        let start = self.offset(bytes.start);
        let old_end = start + units(&self.text[bytes.clone()]);
        self.text.replace_range(bytes, new);
        Ok(Change {
            start,
            old_end,
            new_end: start + units(new),
        })
    }

    fn remove(&mut self, bytes: Range<usize>, cause: Cause) {
        if bytes.is_empty() {
            return;
        }
        let cause = match self.marked {
            Some(_) => Cause::More,
            None => cause,
        };
        // Text that gets shorter is never refused.
        if let Ok(change) = self.apply(bytes, "", cause) {
            self.marked = self.marked.take().and_then(|mark| change.moved_mark(&mark));
            self.provisional = None;
            self.caret(change.start);
        }
    }

    fn caret(&mut self, at: usize) {
        self.selected = at..at;
        self.reversed = false;
    }

    fn select_bytes(&mut self, bytes: Range<usize>, reversed: bool) {
        self.reversed = reversed && !bytes.is_empty();
        let to = self.offset(bytes.start)..self.offset(bytes.end);
        // UIKit also tells where the caret is already.
        if to != self.selected {
            self.history.moved();
        }
        self.selected = to;
        let selected = &self.selected;
        self.marked = self
            .marked
            .take()
            .filter(|mark| mark.start <= selected.start && selected.end <= mark.end);
    }

    /// The UTF-16 offset of a byte offset.
    fn offset(&self, byte: usize) -> usize {
        units(&self.text[..byte])
    }

    /// The bytes of a UTF-16 range, clamped to the text. Half a character
    /// counts as all of it; a caret inside one goes after it.
    fn bytes(&self, range: &Range<usize>) -> Range<usize> {
        let end = self.byte(range.end.max(range.start), true);
        if range.start >= range.end {
            end..end
        } else {
            self.byte(range.start, false)..end
        }
    }

    fn byte(&self, offset: usize, after: bool) -> usize {
        let mut count = 0;
        for (index, c) in self.text.char_indices() {
            if count >= offset {
                return index;
            }
            count += c.len_utf16();
            if count > offset {
                return if after { index + c.len_utf8() } else { index };
            }
        }
        self.text.len()
    }

    fn line_start(&self, at: usize) -> usize {
        self.text[..at].rfind('\n').map_or(0, |at| at + 1)
    }

    fn line_end(&self, at: usize) -> usize {
        self.text[at..]
            .find('\n')
            .map_or(self.text.len(), |next| at + next)
    }

    /// The start of the text without a blank in it before a byte offset, and
    /// before the blanks that are there.
    fn shell_word_before(&self, at: usize) -> usize {
        self.text[..at]
            .trim_end()
            .char_indices()
            .rev()
            .find(|(_, c)| c.is_whitespace())
            .map_or(0, |(blank, c)| blank + c.len_utf8())
    }

    /// The start of the last word that begins before a byte offset.
    fn word_before(&self, at: usize) -> usize {
        self.text[..at]
            .unicode_word_indices()
            .next_back()
            .map_or(0, |(start, _)| start)
    }

    /// The end of the first word after a byte offset.
    fn word_after(&self, at: usize) -> usize {
        self.text[at..]
            .unicode_word_indices()
            .next()
            .map_or(self.text.len(), |(start, word)| at + start + word.len())
    }

    /// The word at a UTF-16 offset, for a double tap; between words, the
    /// characters between them.
    pub fn word_at(&self, at: usize) -> Range<usize> {
        let at = self.byte(at, false);
        let line = self.line_start(at);
        let end = self.line_end(at);
        self.text[line..end]
            .split_word_bound_indices()
            .map(|(start, word)| line + start..line + start + word.len())
            .find(|word| at < word.end)
            .map_or_else(
                || self.offset(end)..self.offset(end),
                |word| self.offset(word.start)..self.offset(word.end),
            )
    }

    /// The start of the visible character before a byte offset.
    fn before(&self, at: usize) -> usize {
        match GraphemeCursor::new(at, self.text.len(), true).prev_boundary(&self.text, 0) {
            Ok(Some(start)) => start,
            _ => self.text[..at]
                .char_indices()
                .next_back()
                .map_or(0, |(start, _)| start),
        }
    }

    /// The end of the visible character after a byte offset.
    fn after(&self, at: usize) -> usize {
        match GraphemeCursor::new(at, self.text.len(), true).next_boundary(&self.text, 0) {
            Ok(Some(end)) => end,
            _ => self.text[at..]
                .chars()
                .next()
                .map_or(at, |c| at + c.len_utf8()),
        }
    }
}

/// Where a UTF-16 offset of raw `text` is after `clean`.
fn cleaned_offset(text: &str, offset: usize) -> usize {
    let mut count = 0;
    for (index, c) in text.char_indices() {
        if count >= offset {
            return units(&clean(&text[..index]));
        }
        count += c.len_utf16();
    }
    units(&clean(text))
}
