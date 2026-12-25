//! What Undo and Redo go back and forward over: the changes of one text, in
//! steps that a person sees as one. The offsets are in bytes.
use super::MAX_TEXT_BYTES;
use std::{collections::VecDeque, ops::Range};

/// The most steps that Undo goes back.
pub const MAX_UNDO_STEPS: usize = 100;
/// The most text that all steps hold, in bytes. One step can have the longest
/// message before it and another one after it.
const MAX_BYTES: usize = 2 * MAX_TEXT_BYTES;

/// How a change continues the step before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Cause {
    /// One typed character: a word is one step.
    Typed,
    /// A key that removes one character: a run of them is one step.
    Removed,
    /// More of a composition or a dictation, which is one step.
    More,
    /// A step of its own.
    Whole,
}

/// The text `old` at `at` became `new`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Step {
    at: usize,
    old: String,
    new: String,
    cause: Cause,
    /// The selection before, in UTF-16 units, and whether it was reversed.
    selected: (Range<usize>, bool),
}

impl Step {
    fn end(&self) -> usize {
        self.at + self.new.len()
    }

    /// Takes the change of `text[bytes]` into `new` in, which came after.
    fn join(&mut self, text: &str, bytes: Range<usize>, new: &str) {
        let start = self.at.min(bytes.start);
        let end = self.end().max(bytes.end);
        let (before, after) = (&text[start..self.at], &text[self.end()..end]);
        self.old = format!("{before}{}{after}", self.old);
        self.new = format!(
            "{}{new}{}",
            &text[start..bytes.start],
            &text[bytes.end..end]
        );
        self.at = start;
    }
}

/// The steps back and forward from the text as it is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct History {
    past: VecDeque<Step>,
    future: Vec<Step>,
    /// The caret was not moved since the last step.
    follows: bool,
    /// How many steps were forgotten because there were too many.
    forgotten: u64,
}

impl History {
    /// How many steps there were from the first text to this one.
    pub(super) fn position(&self) -> u64 {
        self.forgotten + self.past.len() as u64
    }

    /// `text[bytes]` becomes `new`; `selected` is the selection before it.
    pub(super) fn record(
        &mut self,
        text: &str,
        bytes: Range<usize>,
        new: &str,
        cause: Cause,
        selected: (Range<usize>, bool),
    ) {
        self.future.clear();
        let follows = std::mem::replace(&mut self.follows, true);
        let last = self.past.back_mut().filter(|last| match cause {
            Cause::More => true,
            Cause::Whole => false,
            Cause::Typed => {
                let word = last.new.ends_with(char::is_whitespace)
                    && !new.starts_with(char::is_whitespace);
                follows && last.cause == cause && bytes.start == last.end() && !word
            }
            Cause::Removed => {
                follows && last.cause == cause && (bytes.end == last.at || bytes.start == last.at)
            }
        });
        if let Some(last) = last {
            last.join(text, bytes, new);
        } else {
            self.drop_nothing();
            self.past.push_back(Step {
                at: bytes.start,
                old: text[bytes].to_owned(),
                new: new.to_owned(),
                cause,
                selected,
            });
        }
        while self.past.len() > MAX_UNDO_STEPS || self.bytes() > MAX_BYTES {
            self.past.pop_front();
            self.forgotten += 1;
        }
    }

    /// The caret was moved: what is typed next is a step of its own.
    pub(super) fn moved(&mut self) {
        self.follows = false;
    }

    /// Takes the last step back from `text` and gives the selection before it.
    pub(super) fn undo(&mut self, text: &mut String) -> Option<(Range<usize>, bool)> {
        self.drop_nothing();
        self.follows = false;
        let step = self.past.pop_back()?;
        text.replace_range(step.at..step.end(), &step.old);
        let selected = step.selected.clone();
        self.future.push(step);
        Some(selected)
    }

    /// Does the step again that was taken back last, and gives its end.
    pub(super) fn redo(&mut self, text: &mut String) -> Option<usize> {
        self.follows = false;
        let step = self.future.pop()?;
        text.replace_range(step.at..step.at + step.old.len(), &step.new);
        let end = step.end();
        self.past.push_back(step);
        Some(end)
    }

    /// A composition that was given up is a step that changed nothing.
    fn drop_nothing(&mut self) {
        if self.past.back().is_some_and(|last| last.old == last.new) {
            self.past.pop_back();
        }
    }

    fn bytes(&self) -> usize {
        let steps = self.past.iter();
        steps.map(|step| step.old.len() + step.new.len()).sum()
    }
}
