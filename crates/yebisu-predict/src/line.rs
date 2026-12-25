//! One input line as text and a caret, and what editing keys do to it.

use crate::{Style, sym::Sym};
use unicode_width::UnicodeWidthStr;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Glyph {
    pub(crate) sym: Sym,
    pub(crate) width: u8,
    pub(crate) style: Style,
    /// Typed and not yet confirmed.
    pub(crate) guess: bool,
    /// What was typed, where the program shows its suggestion's letter case.
    pub(crate) typed: Option<Sym>,
}

impl Glyph {
    pub(crate) fn new(symbol: &str, style: Style, guess: bool) -> Self {
        Self {
            sym: Sym::new(symbol),
            width: u8::try_from(symbol.width().clamp(1, 2)).unwrap_or(1),
            style,
            guess,
            typed: None,
        }
    }

    /// The same letter, perhaps in the other case.
    pub(crate) fn alike(&self, shown: &str) -> bool {
        self.sym.as_str() == shown
            || self.sym.as_str().to_lowercase() == shown.to_lowercase() && !shown.trim().is_empty()
    }

    /// Takes the letter as the program shows it.
    pub(crate) fn show_as(&mut self, shown: &str) {
        let typed = self.typed.take().unwrap_or_else(|| self.sym.clone());
        self.sym = Sym::new(shown);
        self.typed = (typed != self.sym).then_some(typed);
    }

    /// Shows what was typed again.
    pub(crate) fn restore(&mut self) {
        if let Some(typed) = self.typed.take() {
            self.sym = typed;
        }
    }

    fn class(&self) -> Class {
        let mut chars = self.sym.as_str().chars();
        match chars.next() {
            None => Class::Space,
            Some(c) if c.is_whitespace() => Class::Space,
            Some(c) if c.is_alphanumeric() || c == '_' => Class::Word,
            Some(_) => Class::Punct,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    Space,
    Word,
    Punct,
}

/// What a program's word keys treat as one word.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Words {
    /// Runs of anything but spaces (readline's Ctrl-W).
    Blank,
    /// Runs of letters and digits; punctuation is skipped like a space
    /// (readline's Alt-B, Alt-F, Alt-Backspace).
    #[default]
    Alnum,
}

/// The editable text, without the prompt before it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Line {
    pub(crate) glyphs: Vec<Glyph>,
    /// Index of the glyph the caret stands before.
    pub(crate) caret: usize,
    /// Glyphs before this index are not known to be editable (a prompt).
    pub(crate) floor: usize,
    /// The column a run of up and down keys in a box keeps to.
    pub(crate) goal: Option<u16>,
    /// Text or a line was killed since the last screen: Claude Code changes the hint
    /// on the row above its box.
    pub(crate) killed: bool,
    /// The mark a box shows in place of its usual one: `!` for commands.
    pub(crate) mode: Option<char>,
    /// Esc was the last key: another one may clear the text.
    pub(crate) escaped: bool,
    /// The text was found on the screen, not typed here: it may be a message
    /// from the history, where up and down go on through the history.
    pub(crate) foreign: bool,
    /// The box was emptied by a submit: what the program puts above it is
    /// not known.
    pub(crate) sent: bool,
}

impl Line {
    pub(crate) fn insert(&mut self, glyph: Glyph) {
        let at = self.caret.min(self.glyphs.len());
        self.glyphs.insert(at, glyph);
        self.caret = at + 1;
    }

    pub(crate) fn at_end(&self) -> bool {
        self.caret >= self.glyphs.len()
    }

    /// False when nothing editable is before the caret.
    pub(crate) fn backspace(&mut self) -> bool {
        if self.caret <= self.floor {
            return false;
        }
        self.caret -= 1;
        self.glyphs.remove(self.caret);
        true
    }

    pub(crate) fn delete(&mut self) -> bool {
        if self.at_end() {
            return false;
        }
        self.glyphs.remove(self.caret);
        true
    }

    pub(crate) fn left(&mut self) -> bool {
        if self.caret <= self.floor {
            return false;
        }
        self.caret -= 1;
        true
    }

    pub(crate) fn right(&mut self) -> bool {
        if self.at_end() {
            return false;
        }
        self.caret += 1;
        true
    }

    fn word_start(&self, words: Words) -> usize {
        let skip = |class: Class| match words {
            Words::Blank => class == Class::Space,
            Words::Alnum => class != Class::Word,
        };
        let class = |at: usize| self.glyphs.get(at).map_or(Class::Space, Glyph::class);
        let mut at = self.caret;
        while at > self.floor && skip(class(at - 1)) {
            at -= 1;
        }
        while at > self.floor && !skip(class(at - 1)) {
            at -= 1;
        }
        at
    }

    fn word_end(&self, words: Words) -> usize {
        let skip = |class: Class| match words {
            Words::Blank => class == Class::Space,
            Words::Alnum => class != Class::Word,
        };
        let class = |at: usize| self.glyphs.get(at).map_or(Class::Space, Glyph::class);
        let mut at = self.caret;
        while at < self.glyphs.len() && skip(class(at)) {
            at += 1;
        }
        while at < self.glyphs.len() && !skip(class(at)) {
            at += 1;
        }
        at
    }

    pub(crate) fn word_left(&mut self, words: Words) -> bool {
        let at = self.word_start(words);
        let moved = at != self.caret;
        self.caret = at;
        moved
    }

    pub(crate) fn word_right(&mut self, words: Words) -> bool {
        let at = self.word_end(words);
        let moved = at != self.caret;
        self.caret = at;
        moved
    }

    pub(crate) fn delete_word_left(&mut self, words: Words) -> bool {
        let at = self.word_start(words);
        let changed = at != self.caret;
        self.glyphs.drain(at..self.caret.min(self.glyphs.len()));
        self.caret = at;
        changed
    }

    pub(crate) fn delete_word_right(&mut self, words: Words) -> bool {
        let at = self.word_end(words);
        let changed = at != self.caret;
        self.glyphs.drain(self.caret.min(at)..at);
        changed
    }

    pub(crate) fn home(&mut self) {
        self.caret = self.floor;
    }

    pub(crate) fn end(&mut self) {
        self.caret = self.glyphs.len();
    }

    pub(crate) fn kill_to_end(&mut self) {
        self.glyphs.truncate(self.caret);
    }

    pub(crate) fn kill_to_start(&mut self) {
        let floor = self.floor.min(self.caret);
        self.glyphs.drain(floor..self.caret.min(self.glyphs.len()));
        self.caret = floor;
    }
}
