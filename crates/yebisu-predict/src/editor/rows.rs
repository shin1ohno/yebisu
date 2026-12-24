//! Typing where there is no page: the row for commands of a vi, the prompts
//! of nano, the search of less; and the keys of nano itself.

use super::{
    habits::{Act, Kind},
    text::{After, Text},
    view::{Mode, Stepper, View},
};
use crate::{
    Key, Mods, Named,
    line::{Glyph, Line},
};
use std::sync::Arc;
use unicode_width::UnicodeWidthChar;

/// Whether an ex command asks nothing and stays in the editor.
fn asks_nothing(word: &str) -> bool {
    matches!(
        word,
        "b" | "bn"
            | "bnext"
            | "bp"
            | "close"
            | "e"
            | "edit"
            | "new"
            | "noh"
            | "nohlsearch"
            | "on"
            | "only"
            | "se"
            | "set"
            | "setlocal"
            | "sort"
            | "sp"
            | "split"
            | "tabnew"
            | "up"
            | "update"
            | "vs"
            | "vsplit"
            | "w"
            | "wa"
            | "write"
    )
}

impl Stepper<'_> {
    /// Starts typing a command or a pattern after `prompt`.
    pub(crate) fn ask(&mut self, view: &mut View, prompt: char) {
        let mut line = Line::default();
        let mut buffer = [0; 4];
        line.insert(Glyph::new(
            prompt.encode_utf8(&mut buffer),
            self.style,
            false,
        ));
        line.floor = 1;
        view.entry = Some(line);
        view.mode = Mode::Entry(prompt);
        view.partial.clear();
    }

    pub(super) fn entry(&mut self, view: &mut View, key: &Key, prompt: char) {
        let kind = self.habits.kind;
        let back = match kind {
            Kind::Nano => Mode::Insert,
            _ => Mode::Normal,
        };
        let done = |view: &mut View, mode: Mode, page: bool| {
            view.mode = mode;
            view.entry = None;
            if !page {
                view.page = None;
                view.undo.clear();
            }
        };
        match key {
            Key::Named(Named::Enter, _) => {
                // A command may ask, print or leave; a search only moves.
                let plain = || {
                    view.entry
                        .as_ref()
                        .is_some_and(|entry| kind.vi() && plain(entry))
                };
                let mode = match prompt {
                    '/' | '?' => back,
                    _ if plain() => back,
                    _ => Mode::Unknown,
                };
                return done(view, mode, false);
            }
            Key::Named(Named::Esc, _) => return done(view, back, kind != Kind::Nano),
            Key::Chord('c' | '[', mods) if mods.ctrl => {
                return done(view, back, kind != Kind::Nano);
            }
            _ => {}
        }
        let width = self.area.map_or(u16::MAX, |area| area.right);
        let Some(entry) = view.entry.as_mut() else {
            return;
        };
        let known = match key {
            Key::Text(text) => text.chars().all(|c| {
                let Some(width) = c.width().filter(|width| (1..=2).contains(width)) else {
                    return false;
                };
                let mut buffer = [0; 4];
                let mut glyph = Glyph::new(c.encode_utf8(&mut buffer), self.style, true);
                glyph.width = u8::try_from(width).unwrap_or(1);
                entry.insert(glyph);
                true
            }),
            Key::Named(Named::Backspace, _) | Key::Chord('h', _) => {
                if entry.backspace() {
                    true
                } else if entry.glyphs.len() <= entry.floor && kind != Kind::Nano {
                    return done(view, back, true);
                } else {
                    // It beeps, or erases the prompt too.
                    false
                }
            }
            Key::Named(Named::Delete, _) => entry.delete(),
            Key::Named(Named::Left, mods) if mods.is_none() => entry.left(),
            Key::Named(Named::Right, mods) if mods.is_none() => entry.right(),
            Key::Named(Named::Home, _) | Key::Chord('b', _) => {
                entry.home();
                kind != Kind::Nano
            }
            Key::Named(Named::End, _) | Key::Chord('e', _) => {
                entry.end();
                true
            }
            Key::Chord('u', mods) if mods.ctrl && kind.vi() => {
                entry.kill_to_start();
                true
            }
            Key::Chord('w', mods) if mods.ctrl && kind.vi() => {
                entry.delete_word_left(crate::line::Words::Blank);
                false
            }
            _ => false,
        };
        let columns: usize = entry
            .glyphs
            .iter()
            .map(|glyph| usize::from(glyph.width))
            .sum();
        if !known || columns + 1 >= usize::from(width) {
            view.entry = None;
        }
    }

    pub(super) fn less(&mut self, view: &mut View, key: &Key) {
        view.page = None;
        match key {
            Key::Text(text) => match text.chars().next() {
                Some(prompt @ ('/' | '?')) => self.ask(view, prompt),
                Some('q' | ':' | '-' | '_' | '!' | '|' | 's' | 'v' | '&' | '+' | 'm' | '\'') => {
                    view.mode = Mode::Unknown;
                }
                _ => {}
            },
            Key::Named(..) => {}
            _ => view.mode = Mode::Unknown,
        }
    }

    // ---- nano -------------------------------------------------------------

    pub(super) fn nano(&mut self, view: &mut View, key: &Key) {
        let ctrl = |mods: &Mods| mods.ctrl && !mods.alt && !mods.other;
        match key {
            Key::Chord(c, mods) if ctrl(mods) => match c {
                'a' => self.arrow(view, Named::Home),
                'b' => self.arrow(view, Named::Left),
                'd' => self.delete(view),
                'e' => self.arrow(view, Named::End),
                'f' => self.arrow(view, Named::Right),
                'h' => self.backspace(view),
                'i' => self.tab(view),
                'k' => self.cut_line(view),
                'm' => self.enter(view),
                'n' => self.arrow(view, Named::Down),
                'p' => self.arrow(view, Named::Up),
                'w' => {
                    // The prompt also shows the last pattern.
                    view.entry = None;
                    view.mode = Mode::Entry('/');
                }
                'o' | 'r' | '\\' | '/' | '_' | 't' | 'x' => {
                    view.entry = None;
                    view.mode = Mode::Entry(':');
                }
                _ => self.lose(view, Mode::Insert),
            },
            Key::Named(Named::Esc, _) => self.lose(view, Mode::Unknown),
            Key::Named(_, mods) if mods.is_none() => self.insert(view, key),
            Key::Named(..) | Key::Chord(..) => self.lose(view, Mode::Insert),
            _ => self.insert(view, key),
        }
        // The file always ends in an empty line.
        if let Some(page) = view.page.as_mut()
            && page.after == After::End
            && page.lines.last().is_some_and(|line| line.len() > 0)
        {
            page.lines.push(Arc::new(Text::of(Vec::new())));
        }
    }

    fn cut_line(&mut self, view: &mut View) {
        self.acts.push(Act::Command('K'));
        let Some(page) = view.page.as_mut().filter(|page| page.sure()) else {
            view.page = None;
            return;
        };
        let row = page.caret.line;
        if row + 1 == page.lines.len() && page.line().is_some_and(|line| line.glyphs.is_empty()) {
            return;
        }
        if let Some(line) = page.line_mut() {
            line.cut = false;
        }
        if page.delete_lines(row, row).is_none() {
            view.page = None;
            return;
        }
        view.goal = None;
    }
}

/// Whether an ex command is one that asks nothing: what is typed behind it
/// are commands again, never an answer.
fn plain(entry: &Line) -> bool {
    let text: String = entry
        .glyphs
        .iter()
        .skip(entry.floor)
        .map(|glyph| glyph.sym.as_str())
        .collect();
    let text = text.trim_start_matches(|c: char| c == '%' || c.is_ascii_digit() || c == ',');
    if text.is_empty() {
        return true;
    }
    if let Some(change) = text.strip_prefix("s/") {
        // The flag `c` asks at every place.
        return change.rsplit('/').next().is_some_and(|flags| {
            flags
                .chars()
                .all(|c| matches!(c, 'g' | 'e' | 'i' | 'I' | 'n'))
        });
    }
    let word = text
        .split(|c: char| !c.is_ascii_alphabetic())
        .next()
        .unwrap_or("");
    asks_nothing(word) && !text.contains('|')
}
