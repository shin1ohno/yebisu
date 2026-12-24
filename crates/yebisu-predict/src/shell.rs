//! What the editing keys of the known line editors do. Their word keys and
//! Ctrl-U differ; every rule here was observed on the real editor
//! (`shell_cases.tsv`), and `None` stands for a key whose effect depends on
//! the user's configuration or was not observed.

use crate::{
    Key, Mods, Named, Style,
    apply::{State, apply},
    learn::Edit,
    line::{Glyph, Line},
};

/// A line editor that is known by its program's name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Editor {
    // keep-sorted start
    /// bash, and other programs with GNU readline in its Emacs mode.
    Bash,
    Fish,
    /// Node's `readline`.
    Node,
    /// less: letters are commands but for `/` and `?`, which open a line to
    /// type in on the last row.
    Pager,
    /// Python 3.13's own prompt.
    Pyrepl,
    /// Python's other prompt. It may be GNU readline or libedit, which take
    /// other characters for a word.
    Readline,
    /// The kernel's line discipline: no editor at all.
    Tty,
    Zsh,
    // keep-sorted end
}

/// What a key does to a line, as places in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Deed {
    Move(usize),
    /// Removes from the first place up to the second.
    Cut(usize, usize),
}

/// `/usr/bin/zsh` and the login shell's `-zsh` as `zsh`.
pub(crate) fn base_name(program: &str) -> &str {
    program
        .rsplit('/')
        .next()
        .unwrap_or(program)
        .trim_start_matches('-')
}

/// What `key` does in `editor`: the kind of edit and its result. `whole`: the
/// line is known from its first character on, so that a key which finds
/// nothing to act on is known to do nothing.
pub(crate) fn press(
    editor: Editor,
    state: &State,
    key: &Key,
    style: Style,
    whole: bool,
) -> (Option<Edit>, Option<State>) {
    if editor == Editor::Pager {
        return paged(state, key, style);
    }
    if let Key::Text(text) = key
        && editor == Editor::Fish
    {
        return typed_in_fish(state, text, style);
    }
    if matches!(key, Key::Text(_) | Key::Paste(_)) {
        return apply(state, key, style);
    }
    if !state.ghost.is_empty()
        && state.line.at_end()
        && let Some(taken) = editor.accepted(key, state)
    {
        return (Some(Edit::Accept), accept(state, taken, style));
    }
    let Some(deed) = editor.deed(key, &state.line) else {
        return match editor {
            Editor::Tty => (None, None),
            _ => {
                let (edit, next) = apply(state, key, style);
                match key {
                    Key::Named(name, _) if edit.is_some() => (Some(Edit::Bound(*name)), next),
                    _ => (edit, next),
                }
            }
        };
    };
    let line = &state.line;
    let mut next = state.clone();
    let idle = match deed {
        Deed::Move(to) => {
            next.line.caret = to;
            to == line.caret
        }
        Deed::Cut(from, to) => {
            next.line.glyphs.drain(from..to);
            next.line.caret = from;
            if from < to {
                next.ghost.clear();
                next.line.glyphs.iter_mut().for_each(Glyph::restore);
            }
            from == to
        }
    };
    let edit = kind(key, line.at_end());
    (Some(edit), (whole || !idle).then_some(next))
}

/// less: `/` and what is typed behind it.
fn paged(state: &State, key: &Key, style: Style) -> (Option<Edit>, Option<State>) {
    let line = &state.line;
    let searching = line.floor == 1
        && line
            .glyphs
            .first()
            .is_some_and(|glyph| matches!(glyph.sym.as_str(), "/" | "?"));
    match key {
        Key::Text(_) if searching => apply(state, key, style),
        Key::Named(Named::Backspace, mods) if searching && mods.is_none() => {
            let next = (line.caret > 1 && line.at_end()).then(|| {
                let mut next = state.clone();
                next.line.backspace();
                next
            });
            (Some(Edit::Backspace), next)
        }
        Key::Text(text) if !searching && waits(line) && matches!(text.as_str(), "/" | "?") => {
            let glyph = Glyph::new(text, Style::default(), true);
            let next = State {
                line: Line {
                    glyphs: vec![glyph],
                    caret: 1,
                    floor: 1,
                    ..Line::default()
                },
                ghost: Vec::new(),
            };
            (Some(Edit::Insert), Some(next))
        }
        _ => (None, None),
    }
}

/// less waits for a command: its prompt is `:` or stands in reverse video.
/// An empty line is one that was not seen yet.
fn waits(line: &Line) -> bool {
    let mut signs = line.glyphs.iter().filter(|glyph| !glyph.sym.blank());
    signs.clone().all(|glyph| glyph.style.reversed())
        || signs.next().is_some_and(|glyph| glyph.sym.as_str() == ":") && signs.next().is_none()
}

/// fish suggests without regard to case, and then shows the whole word as it
/// suggests it.
fn typed_in_fish(state: &State, text: &str, style: Style) -> (Option<Edit>, Option<State>) {
    let ahead = state
        .ghost
        .first()
        .is_some_and(|ghost| state.line.at_end() && ghost.alike(text));
    if !ahead {
        let mut plain = state.clone();
        plain.line.glyphs.iter_mut().for_each(Glyph::restore);
        return apply(&plain, &Key::Text(text.to_owned()), style);
    }
    let mut next = state.clone();
    let shown = next.ghost.remove(0).sym;
    let mut glyph = Glyph::new(text, style, true);
    glyph.show_as(shown.as_str());
    next.line.insert(glyph);
    (Some(Edit::Insert), Some(next))
}

/// The suggestion's first `taken` characters become typed text.
fn accept(state: &State, taken: usize, style: Style) -> Option<State> {
    let mut next = state.clone();
    for mut glyph in next.ghost.drain(..taken.min(state.ghost.len())) {
        glyph.style = style;
        glyph.guess = true;
        next.line.insert(glyph);
    }
    (taken > 0).then_some(next)
}

/// Keys that are not known to only edit or move, or to end the line: they may
/// start a search, a count or a command mode.
pub(crate) fn may_change_mode(key: &Key) -> bool {
    match key {
        Key::Named(name, _) => matches!(name, Named::Esc | Named::Insert),
        Key::Chord(c, mods) if mods.ctrl => !"abcdefghijklmnptuwyz_/".contains(*c),
        Key::Chord(c, _) => !"bcdfltuy.<>_*".contains(*c),
        Key::Other => true,
        Key::Text(_) | Key::Paste(_) => false,
    }
}

/// The kind under which the outcome of a known key is remembered.
fn kind(key: &Key, at_end: bool) -> Edit {
    match key {
        Key::Named(Named::Backspace, mods) if mods.is_none() => {
            if at_end {
                Edit::Backspace
            } else {
                Edit::BackspaceInside
            }
        }
        Key::Named(name, mods) if mods.is_none() => match name {
            Named::Delete => Edit::Delete,
            Named::Home => Edit::Home,
            Named::End => Edit::End,
            Named::Left => Edit::MoveLeft,
            _ => Edit::MoveRight,
        },
        Key::Named(Named::Left, _) | Key::Chord('b', Mods { alt: true, .. }) => Edit::WordLeft,
        Key::Named(Named::Right, _) | Key::Chord('f', Mods { alt: true, .. }) => Edit::WordRight,
        Key::Named(..) => Edit::KillPart,
        Key::Chord('d', Mods { alt: true, .. }) => Edit::KillNext,
        Key::Chord(c, _) => match c {
            'a' => Edit::Home,
            'b' => Edit::MoveLeft,
            'd' => Edit::Delete,
            'e' => Edit::End,
            'f' => Edit::MoveRight,
            'h' => Edit::Backspace,
            'k' => Edit::KillEnd,
            'l' => Edit::Redraw,
            'u' => Edit::KillStart,
            _ => Edit::KillWord,
        },
        _ => Edit::Insert,
    }
}

/// Programs that read lines from the terminal as the kernel gives them.
fn plain_reader(name: &str) -> bool {
    const READERS: [&str; 11] = [
        // keep-sorted start
        "bc", "cat", "dc", "ed", "grep", "head", "sed", "sort", "tail", "tee",
        "wc",
        // keep-sorted end
    ];
    READERS.contains(&name)
}

impl Editor {
    /// `bracketed`: bracketed paste is on, which tells Python's own prompt
    /// from the one it draws with readline.
    pub(crate) fn named(program: &str, bracketed: Option<bool>) -> Option<Self> {
        Some(match base_name(program) {
            "bash" => Self::Bash,
            "fish" => Self::Fish,
            "less" | "man" | "more" => Self::Pager,
            "node" => Self::Node,
            name if name.starts_with("python") => {
                if bracketed? {
                    Self::Pyrepl
                } else {
                    Self::Readline
                }
            }
            "zsh" => Self::Zsh,
            name if plain_reader(name) => Self::Tty,
            _ => return None,
        })
    }

    /// Whether the effect of `key` is known, whatever the line is.
    pub(crate) fn knows(self, key: &Key) -> bool {
        let (Key::Named(..) | Key::Chord(..)) = key else {
            return true;
        };
        if self == Self::Pager {
            return matches!(key, Key::Named(Named::Backspace, _));
        }
        let letter = || Glyph::new("a", Style::default(), false);
        let line = Line {
            glyphs: vec![letter(), letter()],
            caret: 1,
            ..Line::default()
        };
        self.deed(key, &line).is_some()
    }

    /// The place `key` changes or goes to; `None` when it is not known.
    pub(crate) fn deed(self, key: &Key, line: &Line) -> Option<Deed> {
        let word = |mods: Mods| (mods.ctrl != mods.alt) && !mods.shift && !mods.other;
        match key {
            Key::Chord(c, mods) if word(*mods) => self.chord(*c, mods.ctrl, line),
            Key::Named(name, mods) if mods.is_none() => self.named_key(*name, line),
            Key::Named(name, mods) if word(*mods) => self.named_word(*name, mods.alt, line),
            _ => None,
        }
    }

    fn chord(self, c: char, ctrl: bool, line: &Line) -> Option<Deed> {
        let (start, at, end) = (line.floor, line.caret, line.glyphs.len());
        if self == Self::Tty {
            return match c {
                'h' if ctrl => self.named_key(Named::Backspace, line),
                'u' if ctrl => Some(Deed::Cut(start, at)),
                'w' if ctrl => plain(line).then(|| Deed::Cut(self.left(line), at)),
                _ => None,
            };
        }
        let last = end.max(at);
        if self == Self::Readline && (!ctrl || c == 'w') {
            return None;
        }
        if !ctrl {
            return Some(match c {
                'b' => Deed::Move(self.left(line)),
                'd' => Deed::Cut(at, self.cut_right(line)),
                'f' => Deed::Move(self.right(line)),
                _ => return None,
            });
        }
        Some(match c {
            'a' => Deed::Move(start),
            'b' => Deed::Move(at.saturating_sub(1).max(start.min(at))),
            'd' if at < end => Deed::Cut(at, at + 1),
            // On an empty line it ends the program; zsh lists completions.
            'd' if end > start && self != Self::Zsh => Deed::Cut(at, at),
            'e' => Deed::Move(last),
            'f' => Deed::Move((at + 1).min(last)),
            'h' => Deed::Cut(at.saturating_sub(1).max(start.min(at)), at),
            'k' => Deed::Cut(at, last),
            // The prompt moves to the top with the line as it is.
            'l' => Deed::Move(at),
            'u' if self == Self::Zsh => Deed::Cut(start.min(at), last),
            'u' => Deed::Cut(start.min(at), at),
            'w' => match self {
                Self::Bash => Deed::Cut(blank_left(line), at),
                Self::Fish => Deed::Cut(path_left(line), at),
                _ => Deed::Cut(self.left(line), at),
            },
            _ => return None,
        })
    }

    fn named_key(self, name: Named, line: &Line) -> Option<Deed> {
        let (start, at, end) = (line.floor, line.caret, line.glyphs.len());
        let (before, last) = (at.saturating_sub(1).max(start.min(at)), end.max(at));
        match name {
            // The kernel removes one byte, whatever it belonged to.
            Named::Backspace if self == Self::Tty && !plain(line) => None,
            Named::Backspace => Some(Deed::Cut(before, at)),
            _ if self == Self::Tty => None,
            Named::Left => Some(Deed::Move(before)),
            Named::Right => Some(Deed::Move((at + 1).min(last))),
            // zsh binds these only where the user's files do.
            _ if self == Self::Zsh => None,
            Named::Delete => Some(Deed::Cut(at, (at + 1).min(last))),
            Named::End => Some(Deed::Move(last)),
            Named::Home => Some(Deed::Move(start)),
            _ => None,
        }
    }

    fn named_word(self, name: Named, alt: bool, line: &Line) -> Option<Deed> {
        let bound = match self {
            Self::Bash | Self::Fish => true,
            Self::Node => !alt,
            Self::Pager | Self::Pyrepl | Self::Readline | Self::Tty | Self::Zsh => false,
        };
        match name {
            Named::Backspace if alt && !matches!(self, Self::Readline | Self::Tty) => {
                Some(Deed::Cut(self.left(line), line.caret))
            }
            Named::Left if bound => Some(Deed::Move(self.left(line))),
            Named::Right if bound => Some(Deed::Move(self.right(line))),
            _ => None,
        }
    }

    /// How much of the suggestion `key` takes into the line.
    fn accepted(self, key: &Key, state: &State) -> Option<usize> {
        if !matches!(self, Self::Fish | Self::Zsh) {
            return None;
        }
        let all = state.ghost.len();
        let word = || {
            let mut whole = state.line.clone();
            whole.glyphs.extend(state.ghost.iter().cloned());
            self.right(&whole).saturating_sub(state.line.caret).min(all)
        };
        match key {
            Key::Named(Named::Right | Named::End, mods) if mods.is_none() => Some(all),
            Key::Named(Named::Right, mods) if self == Self::Fish && !mods.shift => Some(word()),
            Key::Chord('e' | 'f', mods) if mods.ctrl => Some(all),
            Key::Chord('f', mods) if mods.alt => Some(word()),
            _ => None,
        }
    }

    /// Where the word before the caret begins.
    fn left(self, line: &Line) -> usize {
        let before = Back::new(line);
        match self {
            Self::Fish => before.caret - fish_word(&before),
            Self::Node => before.caret - node_word(&before),
            _ => {
                let word = |c: char| self.word(c);
                let skipped = before.run(0, |c| !word(c));
                before.caret - before.run(skipped, word)
            }
        }
    }

    /// Where the key that goes a word right stops.
    fn right(self, line: &Line) -> usize {
        let after = Ahead::new(line);
        let word = |c: char| self.word(c);
        after.caret
            + match self {
                Self::Fish => fish_word(&after),
                Self::Node => node_ahead(&after, node_kind),
                // The start of the next word, not the end of this one.
                Self::Zsh => after.run(after.run(0, word), |c| !word(c)),
                _ => after.run(after.run(0, |c| !word(c)), word),
            }
    }

    /// Where the key that deletes a word right stops.
    fn cut_right(self, line: &Line) -> usize {
        let after = Ahead::new(line);
        let word = |c: char| self.word(c);
        after.caret
            + match self {
                Self::Fish => fish_word(&after),
                Self::Node => node_ahead(&after, |c| {
                    // Here blanks and punctuation are one kind.
                    if node_letter(c) { 2 } else { 1 }
                }),
                _ => after.run(after.run(0, |c| !word(c)), word),
            }
    }

    fn word(self, c: char) -> bool {
        c.is_alphanumeric()
            || match self {
                Self::Tty => c == '_',
                Self::Zsh => "*?_-.[]~=/&;!#$%^(){}<>".contains(c),
                _ => false,
            }
    }
}

/// Only characters of one byte, which the kernel erases as a whole.
fn plain(line: &Line) -> bool {
    line.glyphs.iter().all(|glyph| char_of(glyph).is_ascii())
}

fn char_of(glyph: &Glyph) -> char {
    glyph.sym.as_str().chars().next().unwrap_or(' ')
}

/// The characters from the caret on, in one direction.
trait Way {
    fn char(&self, at: usize) -> Option<char>;

    /// Where the run of characters for which `want` holds ends, from `at`.
    fn run(&self, mut at: usize, want: impl Fn(char) -> bool) -> usize {
        while self.char(at).is_some_and(&want) {
            at += 1;
        }
        at
    }
}

struct Ahead<'a> {
    glyphs: &'a [Glyph],
    caret: usize,
}

impl<'a> Ahead<'a> {
    fn new(line: &'a Line) -> Self {
        let caret = line.caret.min(line.glyphs.len());
        Self {
            glyphs: line.glyphs.get(caret..).unwrap_or_default(),
            caret,
        }
    }
}

impl Way for Ahead<'_> {
    fn char(&self, at: usize) -> Option<char> {
        self.glyphs.get(at).map(char_of)
    }
}

struct Back<'a> {
    glyphs: &'a [Glyph],
    caret: usize,
}

impl<'a> Back<'a> {
    fn new(line: &'a Line) -> Self {
        let caret = line.caret.min(line.glyphs.len());
        Self {
            glyphs: line
                .glyphs
                .get(line.floor.min(caret)..caret)
                .unwrap_or_default(),
            caret,
        }
    }
}

impl Way for Back<'_> {
    fn char(&self, at: usize) -> Option<char> {
        let index = self.glyphs.len().checked_sub(at + 1)?;
        self.glyphs.get(index).map(char_of)
    }
}

/// readline's Ctrl-W: blanks, then anything else.
fn blank_left(line: &Line) -> usize {
    let before = Back::new(line);
    let skipped = before.run(0, char::is_whitespace);
    before.caret - before.run(skipped, |c| !c.is_whitespace())
}

/// fish: one character of any kind, then what belongs to it. Punctuation
/// takes the blanks after it or the word after it, but not both.
fn fish_word(way: &impl Way) -> usize {
    let Some(first) = way.char(0) else {
        return 0;
    };
    if first.is_alphanumeric() {
        return way.run(1, char::is_alphanumeric);
    }
    let blanks = way.run(1, char::is_whitespace);
    if first.is_whitespace() || blanks == 1 {
        way.run(blanks, char::is_alphanumeric)
    } else {
        blanks
    }
}

/// fish's Ctrl-W: back over one part of a path.
fn path_left(line: &Line) -> usize {
    let part = |c: char| !c.is_whitespace() && !"/={,}'\":@|;<>&".contains(c);
    let joint = |c: char| !c.is_whitespace() && !part(c);
    let before = Back::new(line);
    let mut at = usize::from(before.char(0).is_some_and(joint));
    at = before.run(at, char::is_whitespace);
    at = match before.char(at) {
        Some(c) if c == '/' || part(c) => before.run(before.run(at, |c| c == '/'), part),
        _ => before.run(at, joint),
    };
    before.caret - at
}

/// JavaScript's `\w`.
fn node_letter(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn node_kind(c: char) -> u8 {
    if c.is_whitespace() {
        0
    } else if node_letter(c) {
        2
    } else {
        1
    }
}

/// Blanks, then one run of letters or of punctuation.
fn node_word(way: &impl Way) -> usize {
    let at = way.run(0, char::is_whitespace);
    match way.char(at).map(node_kind) {
        Some(kind) => way.run(at, |c| node_kind(c) == kind),
        None => at,
    }
}

/// One run of a kind, then blanks.
fn node_ahead(way: &impl Way, kind: impl Fn(char) -> u8) -> usize {
    let at = match way.char(0) {
        Some(c) if c.is_whitespace() => way.run(0, char::is_whitespace),
        Some(c) => way.run(0, |next| kind(next) == kind(c)),
        None => 0,
    };
    way.run(at, char::is_whitespace)
}

#[cfg(test)]
#[path = "shell_tests.rs"]
mod tests;
