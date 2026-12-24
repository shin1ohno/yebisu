//! What one key does to a line editor's text.

use crate::{
    Key, Mods, Named, Style,
    learn::{Edit, named},
    line::{Glyph, Line, Words},
};
use unicode_width::UnicodeWidthChar;

/// The longest single-line paste treated as typing; programs fold longer.
const MAX_PASTE: usize = 200;

/// A line and the suggestion the program still shows after it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct State {
    pub(crate) line: Line,
    pub(crate) ghost: Vec<Glyph>,
}

/// The kind of edit and its result; no result for a key whose effect only
/// the program knows.
pub(crate) fn apply(state: &State, key: &Key, style: Style) -> (Option<Edit>, Option<State>) {
    let inside = !state.line.at_end();
    let edit = match key {
        Key::Text(text) => return insert(state, text, style, None),
        Key::Paste(text) if text.chars().count() <= MAX_PASTE => {
            return insert(state, text, style, Some(Edit::Paste));
        }
        Key::Named(name, mods) => match edit_named(*name, *mods, inside) {
            Some(edit) => edit,
            None => return (None, None),
        },
        Key::Chord(c, mods) => match edit_chord(*c, *mods, inside) {
            Some(edit) => edit,
            None => return (None, None),
        },
        Key::Paste(_) | Key::Other => return (None, None),
    };
    let mut next = state.clone();
    let line = &mut next.line;
    let blank_words = matches!(key, Key::Chord('w', _));
    let words = if blank_words {
        Words::Blank
    } else {
        Words::Alnum
    };
    let done = match edit {
        Edit::Backspace | Edit::BackspaceInside => line.backspace(),
        Edit::Delete => line.delete(),
        Edit::MoveLeft => line.left(),
        // At the end of the text a suggestion would be accepted.
        Edit::MoveRight => line.right(),
        Edit::Home => {
            line.home();
            true
        }
        Edit::End => {
            let moved = !line.at_end();
            line.end();
            moved || state.ghost.is_empty()
        }
        Edit::KillEnd => {
            line.kill_to_end();
            true
        }
        Edit::KillStart => {
            line.kill_to_start();
            true
        }
        Edit::KillWord if matches!(key, Key::Chord('d', _)) => line.delete_word_right(words),
        Edit::KillWord => line.delete_word_left(words),
        Edit::WordLeft => line.word_left(words),
        Edit::WordRight => line.word_right(words),
        _ => false,
    };
    if !done {
        // Nothing to act on as far as this line is known.
        return (Some(edit), None);
    }
    if next.line.glyphs != state.line.glyphs {
        next.ghost.clear();
    }
    (Some(edit), Some(next))
}

fn insert(
    state: &State,
    text: &str,
    style: Style,
    as_kind: Option<Edit>,
) -> (Option<Edit>, Option<State>) {
    let inside = !state.line.at_end();
    let mut wide = false;
    let mut next = state.clone();
    for c in text.chars() {
        let Some(width) = c.width().filter(|width| (1..=2).contains(width)) else {
            // Control and combining characters: the program decides.
            return (None, None);
        };
        wide |= width == 2;
        let mut buffer = [0; 4];
        let glyph = Glyph::new(c.encode_utf8(&mut buffer), style, true);
        // Typing along a suggestion keeps its rest; anything else drops it.
        if next
            .ghost
            .first()
            .is_some_and(|ghost| ghost.sym == glyph.sym)
        {
            next.ghost.remove(0);
        } else {
            next.ghost.clear();
        }
        next.line.insert(glyph);
    }
    if text.is_empty() {
        return (None, None);
    }
    let first = state.line.caret == state.line.floor && !inside;
    let edit = match (as_kind, first, text.chars().next()) {
        (Some(kind), ..) => kind,
        (None, true, Some(c)) if c.is_ascii_punctuation() => Edit::First(c.into()),
        _ if inside => Edit::InsertInside,
        _ if wide => Edit::Wide,
        _ => Edit::Insert,
    };
    (Some(edit), Some(next))
}

fn edit_named(name: Named, mods: Mods, inside: bool) -> Option<Edit> {
    let word = mods.alt || mods.ctrl;
    if mods.other {
        return None;
    }
    if !word {
        // Shift does not change these keys in a line editor.
        return named(name, inside);
    }
    match name {
        Named::Backspace => Some(Edit::KillWord),
        Named::Left => Some(Edit::WordLeft),
        Named::Right => Some(Edit::WordRight),
        _ => None,
    }
}

fn edit_chord(c: char, mods: Mods, inside: bool) -> Option<Edit> {
    if mods.other || mods.shift || mods.ctrl == mods.alt {
        return None;
    }
    if mods.ctrl {
        return Some(match c {
            'a' => Edit::Home,
            'b' => Edit::MoveLeft,
            'd' if inside => Edit::Delete,
            'e' => Edit::End,
            'f' => Edit::MoveRight,
            'h' if inside => Edit::BackspaceInside,
            'h' => Edit::Backspace,
            'k' => Edit::KillEnd,
            'u' => Edit::KillStart,
            'w' => Edit::KillWord,
            _ => return None,
        });
    }
    Some(match c {
        'b' => Edit::WordLeft,
        'd' => Edit::KillWord,
        'f' => Edit::WordRight,
        _ => return None,
    })
}
