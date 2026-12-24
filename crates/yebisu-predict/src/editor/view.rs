//! What an editor shows and is about to do: the state that one key turns
//! into the next.

use super::{
    habits::{Above, Act, Habits, Kind},
    lay::{Area, follow, spans},
    text::{After, Page, Place, Text, blanks, class},
};
use crate::{
    Key, Mods, Named, Style,
    line::{Glyph, Line},
};
use std::sync::Arc;
use unicode_width::UnicodeWidthChar;

/// Columns where a setup may break a line that is being typed; one that breaks
/// a little later is found out by its first break.
const WIDTHS: [u16; 2] = [72, 78];

/// Changes that can be taken back.
const UNDO: usize = 8;
/// Ex commands that ask nothing and stay in the editor.
const PLAIN: [&str; 26] = [
    // keep-sorted start
    "b",
    "bn",
    "bnext",
    "bp",
    "close",
    "e",
    "edit",
    "new",
    "noh",
    "nohlsearch",
    "on",
    "only",
    "se",
    "set",
    "setlocal",
    "sort",
    "sp",
    "split",
    "tabnew",
    "up",
    "update",
    "vs",
    "vsplit",
    "w",
    "wa",
    "write",
    // keep-sorted end
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    /// Letters are commands.
    Normal,
    Insert,
    /// Letters take the place of the text under the caret.
    Replace,
    /// A selection grows from `View::anchor`.
    Visual {
        lines: bool,
    },
    /// A command or a pattern is typed on its own row; its first character.
    Entry(char),
    /// Only the program knows.
    Unknown,
}

impl Mode {
    /// Typed letters appear in the text.
    pub(crate) fn types(self) -> bool {
        matches!(self, Self::Insert | Self::Replace)
    }
}

/// Text that a command took, to be put elsewhere.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Register {
    pub(crate) text: Vec<Vec<Glyph>>,
    pub(crate) lines: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct View {
    pub(crate) mode: Mode,
    /// The window with the caret; `None` when only the program knows it.
    pub(crate) page: Option<Page>,
    /// The row on which a command is typed, with its prompt.
    pub(crate) entry: Option<Line>,
    /// The keys of a command that is not complete.
    pub(crate) partial: String,
    /// Where the insertion began: some setups keep backspace after it.
    pub(crate) begun: Option<Place>,
    /// The column that up and down try to reach.
    pub(crate) goal: Option<usize>,
    /// The end of the insertion repeats it (`5o`).
    pub(crate) repeats: bool,
    pub(crate) register: Option<Register>,
    pub(crate) anchor: Option<Place>,
    /// The text before each of the last changes, the oldest first: what `u`
    /// brings back.
    pub(crate) undo: Vec<Arc<Page>>,
    /// The last character search: its command and its character.
    pub(crate) sought: Option<(char, char)>,
}

impl View {
    pub(crate) fn new(mode: Mode, page: Option<Page>) -> Self {
        Self {
            mode,
            page,
            entry: None,
            partial: String::new(),
            begun: None,
            goal: None,
            repeats: false,
            register: None,
            anchor: None,
            undo: Vec::new(),
            sought: None,
        }
    }

    /// The text is about to change: `u` will come back to it as it is.
    pub(crate) fn remember(&mut self) {
        match &self.page {
            Some(page) if page.sure() => {
                if self.undo.len() >= UNDO {
                    self.undo.remove(0);
                }
                self.undo.push(Arc::new(page.clone()));
            }
            _ => self.undo.clear(),
        }
    }

    /// The text is known: a guess can be drawn.
    pub(crate) fn clear(&self) -> bool {
        match self.mode {
            Mode::Entry(_) => self.entry.is_some(),
            Mode::Unknown => false,
            _ => self.page.as_ref().is_some_and(Page::sure),
        }
    }
}

/// Does one key to a view.
pub(crate) struct Stepper<'a> {
    pub(crate) habits: &'a Habits,
    pub(crate) area: Option<Area>,
    /// The look of plain text here.
    pub(crate) style: Style,
    /// What the result rests on.
    pub(crate) acts: Vec<Act>,
}

impl Stepper<'_> {
    pub(crate) fn step(&mut self, before: &View, key: &Key) -> View {
        let mut view = before.clone();
        match view.mode {
            Mode::Unknown => {
                if matches!(key, Key::Named(Named::Esc, _)) && self.habits.kind.vi() {
                    view.mode = Mode::Normal;
                }
                view.page = None;
                view.entry = None;
            }
            Mode::Entry(prompt) => self.entry(&mut view, key, prompt),
            Mode::Insert | Mode::Replace if self.habits.kind == Kind::Nano => {
                self.nano(&mut view, key);
            }
            Mode::Insert | Mode::Replace => self.insert(&mut view, key),
            Mode::Normal | Mode::Visual { .. } if self.habits.kind == Kind::Less => {
                self.less(&mut view, key);
            }
            Mode::Normal | Mode::Visual { .. } => self.normal(&mut view, key),
        }
        self.scroll(&mut view);
        view
    }

    /// Moves the window after the caret, as far as that can be known.
    fn scroll(&mut self, view: &mut View) {
        let Some(area) = self.area else {
            return;
        };
        let wrap = self.habits.wrap();
        let (least, most) = self.habits.margin;
        let Some(page) = view.page.as_mut() else {
            return;
        };
        if !page.follow {
            return;
        }
        // Rows between the caret's line and the window's last row.
        let heights = |page: &Page| -> usize {
            page.lines
                .iter()
                .take(page.caret.line + 1)
                .map(|line| spans(line, area.width(), wrap).len())
                .sum()
        };
        let rows = usize::from(area.height());
        let below = rows.saturating_sub(heights(page));
        let left = page.lines.len().saturating_sub(page.caret.line + 1);
        // With the whole rest of the file in the window it stays.
        let ends = page.after == After::End && left <= below;
        let below = u8::try_from(below).unwrap_or(u8::MAX);
        if !ends && below >= least && below < most && below < 9 {
            self.acts.push(Act::Margin(below));
        }
        // Lines above the first one that is known come into view.
        if page.caret.line < usize::from(least) && !page.top {
            self.acts.push(Act::Scroll);
        }
        let spill = self.habits.kind != Kind::Vim;
        let gone = follow(page, &area, wrap, usize::from(least), spill);
        if gone > 1 {
            self.acts.push(Act::Scroll);
        }
        if gone > 0 {
            let up = |place: Option<Place>| {
                place.and_then(|place| {
                    Some(Place {
                        line: place.line.checked_sub(usize::try_from(gone).ok()?)?,
                        at: place.at,
                    })
                })
            };
            view.begun = up(view.begun);
            view.anchor = up(view.anchor);
        }
    }

    /// Only the program knows what the window shows now.
    pub(crate) fn lose(&mut self, view: &mut View, mode: Mode) {
        view.mode = mode;
        view.page = None;
        view.partial.clear();
        view.anchor = None;
        view.goal = None;
        view.undo.clear();
    }

    // ---- typing -----------------------------------------------------------

    fn insert(&mut self, view: &mut View, key: &Key) {
        match key {
            Key::Text(text) => {
                for c in text.chars() {
                    self.type_char(view, c);
                }
            }
            Key::Paste(text) if !text.contains(['\n', '\r', '\t']) => {
                self.acts.push(Act::Put);
                for c in text.chars() {
                    self.plain(view, c);
                }
            }
            Key::Named(name, mods) if mods.is_none() || *mods == Mods { shift: true, ..Mods::NONE } => {
                self.insert_named(view, *name);
            }
            Key::Chord(c, mods) if mods.ctrl && !mods.alt && !mods.other => match c {
                'h' => self.backspace(view),
                'c' | '[' => self.leave_insert(view),
                'j' | 'm' => self.enter(view),
                'i' => self.tab(view),
                'u' | 'w' => self.erase_back(view, *c == 'u'),
                _ => self.lose(view, if *c == 'o' { Mode::Unknown } else { view.mode }),
            },
            Key::Paste(_) => self.lose(view, view.mode),
            _ => self.lose(view, Mode::Unknown),
        }
    }

    fn insert_named(&mut self, view: &mut View, name: Named) {
        match name {
            Named::Enter => self.enter(view),
            Named::Backspace => self.backspace(view),
            Named::Delete => self.delete(view),
            Named::Tab => self.tab(view),
            Named::Esc => self.leave_insert(view),
            Named::Left
            | Named::Right
            | Named::Up
            | Named::Down
            | Named::Home
            | Named::End => self.arrow(view, name),
            Named::Insert => {
                view.mode = if view.mode == Mode::Insert {
                    Mode::Replace
                } else {
                    Mode::Insert
                };
            }
            Named::BackTab | Named::PageUp | Named::PageDown => self.lose(view, view.mode),
        }
    }

    /// The look a typed character gets: that of the text it continues.
    fn look(&self, page: &Page) -> Style {
        page.caret
            .at
            .checked_sub(1)
            .and_then(|at| page.line()?.glyphs.get(at))
            .filter(|glyph| !glyph.sym.blank())
            .map_or(self.style, |glyph| glyph.style)
    }

    fn glyph(&self, page: &Page, c: char) -> Option<Glyph> {
        let width = c.width().filter(|width| (1..=2).contains(width))?;
        let mut buffer = [0; 4];
        let mut glyph = Glyph::new(c.encode_utf8(&mut buffer), self.look(page), true);
        glyph.width = u8::try_from(width).unwrap_or(1);
        Some(glyph)
    }

    /// Puts `c` at the caret and nothing else.
    pub(crate) fn plain(&mut self, view: &mut View, c: char) {
        let replaces = view.mode == Mode::Replace;
        let glyph = view.page.as_ref().and_then(|page| self.glyph(page, c));
        let Some(page) = view.page.as_mut() else {
            return;
        };
        let Some(glyph) = glyph.filter(|_| page.sure()) else {
            view.page = None;
            return;
        };
        self.acts.push(Act::Type);
        let rows = |page: &Page| {
            let area = self.area?;
            Some(spans(page.line()?, area.width(), self.habits.wrap()).len())
        };
        let before = rows(page);
        if replaces {
            let at = page.caret.at;
            if let Some(line) = page.line_mut()
                && at < line.len()
            {
                line.glyphs.remove(at);
            }
        }
        page.insert(glyph);
        view.goal = None;
        // Behind a row that is just full every setup puts the caret on the
        // next one; what it does with one letter more has to be seen.
        let slides = self.habits.kind == Kind::Nano
            && self.area.is_some_and(|area| {
                let width = usize::from(area.width());
                page.line().is_some_and(|line| {
                    line.column(line.len()) >= width || line.column(page.caret.at) + 2 >= width
                })
            });
        if self.habits.wrap.is_none() && (rows(page) != before || slides) {
            self.acts.push(Act::Past);
        }
    }

    fn type_char(&mut self, view: &mut View, c: char) {
        if view.mode == Mode::Replace {
            return self.plain(view, c);
        }
        let Some(page) = view.page.as_mut().filter(|page| page.sure()) else {
            view.page = None;
            return;
        };
        let at = page.caret.at;
        let next = page.line().and_then(|line| line.first_char(at));
        let closer = matches!(c, ')' | ']' | '}' | '"' | '\'' | '`');
        if closer && next == Some(c) && page.stale == 0 {
            self.acts.push(Act::Skip(c));
            let paired = self
                .habits
                .partner
                .values()
                .any(|partner| *partner == Some(c));
            if paired {
                page.caret.at += 1;
                view.goal = None;
                return;
            }
        }
        if !c.is_whitespace() {
            self.break_long(view, c);
        }
        if matches!(c, ')' | ']' | '}') {
            self.close_block(view, c);
        }
        self.plain(view, c);
        if let Some(partner) = self.habits.partner.get(&c).copied().flatten()
            && let Some(page) = view.page.as_mut()
            && let Some(glyph) = self.glyph(page, partner)
        {
            page.insert(glyph);
            page.caret.at -= 1;
        }
        if matches!(c, '(' | '[' | '{' | '"' | '\'' | '`') {
            let inside = next.is_some_and(|next| !next.is_whitespace());
            self.acts
                .push(if inside { Act::Open(c) } else { Act::Pair(c) });
        }
    }

    /// A closing bracket that is the first on its line may go back to where
    /// its block began.
    fn close_block(&mut self, view: &mut View, c: char) {
        let Some(page) = view.page.as_mut() else {
            return;
        };
        let at = page.caret.at;
        let begins = page.line().is_some_and(|line| line.indent() >= at);
        if at == 0 || !begins || !self.habits.indents {
            return;
        }
        let Some(block) = block_indent(page, c).filter(|block| *block != at) else {
            return;
        };
        self.acts.push(Act::Dedent(c));
        if !self.habits.closes {
            return;
        }
        let blank = Glyph::new(" ", self.style, false);
        if let Some(line) = page.line_mut() {
            line.glyphs.drain(..at);
            line.glyphs.splice(..0, vec![blank; block]);
        }
        page.caret.at = block;
    }

    /// Some setups break a line at a blank once it grows past a column.
    fn break_long(&mut self, view: &mut View, c: char) {
        let Some(page) = view.page.as_mut() else {
            return;
        };
        let at = page.caret.at;
        let Some(line) = page.line() else { return };
        let column = line.column(at) + c.width().unwrap_or(1);
        let Some(width) = self.habits.width else {
            let blank = line.glyphs.iter().take(at).any(|glyph| glyph.sym.blank());
            let crossed = WIDTHS
                .iter()
                .find(|&&width| line.column(at) <= usize::from(width) && column > usize::from(width));
            let last = u16::try_from(column.saturating_sub(1)).unwrap_or(u16::MAX);
            if blank && last >= 72 && self.habits.kind.vi() {
                self.acts.push(Act::Cross(crossed.copied().unwrap_or(last)));
            }
            return;
        };
        if column <= usize::from(width) {
            return;
        }
        let indent = line.indent();
        let found = (indent..at).rev().find(|&index| {
            line.glyphs.get(index).is_some_and(|glyph| glyph.sym.blank())
                && line.column(index) <= usize::from(width)
        });
        let Some(blank) = found else { return };
        self.acts.push(Act::Cross(width));
        let typed = at - blank - 1;
        page.caret.at = blank + 1;
        let prefix = if self.habits.indents { indent } else { 0 };
        page.split(blanks(prefix, self.style), true);
        page.caret.at = prefix + typed;
    }

    fn enter(&mut self, view: &mut View) {
        let Some(page) = view.page.as_mut().filter(|page| page.sure()) else {
            view.page = None;
            return;
        };
        if page.line().is_some_and(|line| line.cut) && self.habits.kind.vi() {
            view.page = None;
            return;
        }
        page.settle();
        let at = page.caret.at;
        let prefix = page
            .line()
            .map(|line| self.prefix(line, at, Act::Line))
            .unwrap_or_default();
        page.split(prefix, self.habits.indents);
        view.goal = None;
    }

    /// What a new line under the first `at` glyphs of `line` begins with.
    pub(crate) fn prefix(
        &mut self,
        line: &Text,
        at: usize,
        act: impl Fn(Above) -> Act,
    ) -> Vec<Glyph> {
        let indent = line.indent().min(at);
        let columns = line.column(indent);
        if columns > 0 {
            self.acts.push(Act::Indent);
        }
        let above = above(line, at);
        let settled = self.habits.seen(Act::Indent) && !self.habits.indents;
        if above != Above::Plain && !settled {
            self.acts.push(act(above));
        }
        if !self.habits.indents {
            return Vec::new();
        }
        let more = self.habits.after.get(&above).copied().unwrap_or(0);
        let columns = i32::try_from(columns).unwrap_or(0) + i32::from(more);
        let mut prefix = blanks(usize::try_from(columns).unwrap_or(0), self.style);
        if let Above::Leader(c) = above
            && self.habits.leaders.get(&c) == Some(&true)
        {
            let sign = line
                .glyphs
                .iter()
                .skip(indent)
                .take_while(|glyph| !glyph.sym.blank())
                .cloned();
            prefix.extend(sign);
            prefix.push(Glyph::new(" ", self.style, false));
        }
        prefix
    }

    fn backspace(&mut self, view: &mut View) {
        let begun = view.begun;
        let Some(page) = view.page.as_mut().filter(|page| page.sure()) else {
            view.page = None;
            return;
        };
        view.goal = None;
        let Place { line: row, at } = page.caret;
        if at == 0 {
            if page.line().is_some_and(|line| line.lead > 0) {
                view.page = None;
                return;
            }
            if row == 0 && page.top {
                return;
            }
            self.acts.push(Act::EraseJoin);
            if self.habits.joins && !page.join_up() {
                view.page = None;
            }
            return;
        }
        if view.mode == Mode::Replace {
            // Brings back what stood there.
            view.page = None;
            return;
        }
        if begun.is_some_and(|begun| begun.line == row && at <= begun.at) {
            self.acts.push(Act::EraseStart);
            if !self.habits.past_start {
                return;
            }
        }
        let habits = self.habits;
        let stale = page.stale;
        let Some(line) = page.line_mut() else { return };
        let (before, next) = (line.first_char(at - 1), line.first_char(at));
        let pair = before.and_then(|c| habits.partner.get(&c).copied().flatten());
        let mut count = 1;
        if pair.is_some() && pair == next {
            self.acts.push(Act::ErasePair);
            line.glyphs.remove(at);
        } else if line.indent() >= at {
            if at > 1 {
                self.acts.push(Act::EraseIndent);
            }
            if habits.erases_tab && habits.tab > 0 {
                count = at - (at - 1) / usize::from(habits.tab) * usize::from(habits.tab);
            }
        } else if !line.glyphs.get(at - 1).is_some_and(|glyph| glyph.sym.blank()) || next.is_some()
        {
            self.acts.push(Act::Erase);
        }
        if habits.leaves {
            page.caret.at -= count;
            page.stale = stale + count;
            return;
        }
        line.glyphs.drain(at - count..at);
        line.auto = false;
        page.caret.at -= count;
        page.follow = true;
    }

    /// Ctrl-W and Ctrl-U: back to a word's or the insertion's start.
    fn erase_back(&mut self, view: &mut View, all: bool) {
        let begun = view.begun;
        let Some(page) = view.page.as_mut().filter(|page| page.sure()) else {
            view.page = None;
            return;
        };
        let Place { line: row, at } = page.caret;
        let start = begun
            .filter(|begun| begun.line == row && begun.at < at)
            .map_or(0, |begun| begun.at);
        let Some(line) = page.line_mut() else { return };
        self.acts.push(Act::Command(if all { 'U' } else { 'W' }));
        let mut to = at;
        if all {
            to = start.max(line.indent().min(at));
        } else {
            let kind = |index: usize| class(line.glyphs.get(index), false);
            while to > start && kind(to - 1) == 0 {
                to -= 1;
            }
            let word = to.checked_sub(1).map_or(0, kind);
            while to > start && kind(to - 1) == word {
                to -= 1;
            }
        }
        if to == at || self.habits.leaves {
            view.page = None;
            return;
        }
        line.glyphs.drain(to..at);
        page.caret.at = to;
        page.follow = true;
    }

    fn delete(&mut self, view: &mut View) {
        let Some(page) = view.page.as_mut().filter(|page| page.sure()) else {
            view.page = None;
            return;
        };
        self.acts.push(Act::Arrow);
        if self.habits.raw_arrows {
            view.page = None;
            view.mode = Mode::Unknown;
            return;
        }
        page.settle();
        let at = page.caret.at;
        let end = page.line().map_or(0, Text::len);
        if at < end {
            if let Some(line) = page.line_mut() {
                line.glyphs.remove(at);
            }
            page.follow = true;
            return;
        }
        if page.near(1).is_none() && page.after == After::End {
            return;
        }
        self.acts.push(Act::EraseJoin);
        page.caret = Place {
            line: page.caret.line + 1,
            at: 0,
        };
        if !page.sure() || !page.join_up() {
            view.page = None;
        }
    }

    fn tab(&mut self, view: &mut View) {
        let Some(page) = view.page.as_mut().filter(|page| page.sure()) else {
            view.page = None;
            return;
        };
        self.acts.push(Act::Tab);
        let stop = usize::from(self.habits.tab.max(1));
        let column = page.line().map_or(0, |line| line.column(page.caret.at));
        for _ in column..(column / stop + 1) * stop {
            page.insert(Glyph::new(" ", self.style, true));
        }
        view.goal = None;
    }

    fn arrow(&mut self, view: &mut View, name: Named) {
        self.acts.push(Act::Arrow);
        if self.habits.raw_arrows {
            self.acts.push(Act::Indent);
            let letter = match name {
                Named::Up => 'A',
                Named::Down => 'B',
                Named::Right => 'C',
                Named::Left => 'D',
                Named::Home => 'H',
                _ => 'F',
            };
            self.leave_insert(view);
            self.normal(view, &Key::Text("O".to_owned()));
            self.plain(view, letter);
            return;
        }
        let flows = self.habits.kind == Kind::Nano;
        let Some(page) = view.page.as_mut().filter(|page| page.sure()) else {
            view.page = None;
            return;
        };
        page.settle();
        page.follow = true;
        let mut goal = None;
        let end = page.line().map_or(0, Text::len);
        match name {
            Named::Left if page.caret.at > 0 => page.caret.at -= 1,
            Named::Right if page.caret.at < end => page.caret.at += 1,
            Named::Left if flows && page.caret.line > 0 => {
                page.caret.line -= 1;
                page.caret.at = page.line().map_or(0, Text::len);
            }
            Named::Right if flows && page.near(1).is_some() => {
                page.caret = Place {
                    line: page.caret.line + 1,
                    at: 0,
                };
            }
            Named::Home => {
                if flows {
                    // nano goes to the first letter and then to the edge.
                    let first = page.line().map_or(0, Text::indent);
                    page.caret.at = 0;
                    if first > 0 {
                        view.page = None;
                        return;
                    }
                } else {
                    page.caret.at = 0;
                }
            }
            Named::End => {
                page.caret.at = end;
                goal = Some(usize::MAX);
            }
            Named::Up | Named::Down => {
                let column = view.goal.unwrap_or_else(|| {
                    page.line().map_or(0, |line| line.column(page.caret.at))
                });
                goal = Some(column);
                let down = if name == Named::Down { 1 } else { -1 };
                if doubtful(page, down) {
                    self.acts.push(Act::Rows);
                }
                if !vertical(page, down, column) {
                    view.page = None;
                    return;
                }
            }
            _ => {}
        }
        let unseen = |line: &Text| {
            line.cut && page.caret.at >= line.len() || line.lead > 0 && page.caret.at == 0
        };
        if page.line().is_some_and(unseen) {
            view.page = None;
            return;
        }
        view.goal = goal;
        view.begun = Some(page.caret);
        // What is typed from here on is a change of its own.
        view.undo.clear();
    }

    /// Esc: the caret goes back one, and blanks nobody typed go.
    pub(crate) fn leave_insert(&mut self, view: &mut View) {
        view.mode = Mode::Normal;
        view.partial.clear();
        if std::mem::take(&mut view.repeats) {
            view.page = None;
            view.undo.clear();
        }
        let Some(page) = view.page.as_mut() else {
            return;
        };
        page.settle();
        if let Some(line) = page.line_mut()
            && line.auto
        {
            line.glyphs.clear();
            line.auto = false;
            page.caret.at = 0;
        }
        page.caret.at = page.caret.at.saturating_sub(1);
        page.clamp();
        view.begun = None;
        view.goal = None;
        if view.undo.last().is_some_and(|old| old.lines == page.lines) {
            // Nothing was typed: no change to take back.
            view.undo.pop();
        }
    }

    // ---- the row for commands ---------------------------------------------

    /// Starts typing a command or a pattern after `prompt`.
    pub(crate) fn ask(&mut self, view: &mut View, prompt: char) {
        let mut line = Line::default();
        let mut buffer = [0; 4];
        line.insert(Glyph::new(prompt.encode_utf8(&mut buffer), self.style, false));
        line.floor = 1;
        view.entry = Some(line);
        view.mode = Mode::Entry(prompt);
        view.partial.clear();
    }

    fn entry(&mut self, view: &mut View, key: &Key, prompt: char) {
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

    fn less(&mut self, view: &mut View, key: &Key) {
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

    fn nano(&mut self, view: &mut View, key: &Key) {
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
        return change
            .rsplit('/')
            .next()
            .is_some_and(|flags| flags.chars().all(|c| matches!(c, 'g' | 'e' | 'i' | 'I' | 'n')));
    }
    let word = text
        .split(|c: char| !c.is_ascii_alphabetic())
        .next()
        .unwrap_or("");
    PLAIN.contains(&word) && !text.contains('|')
}

/// Whether a line passed on the way `down` may have more rows than it is
/// taken to have.
pub(crate) fn doubtful(page: &Page, down: isize) -> bool {
    let to = page.caret.line.saturating_add_signed(down);
    let passed = if down < 0 {
        to.saturating_sub(1)..page.caret.line
    } else {
        page.caret.line..to.min(page.lines.len())
    };
    page.lines
        .get(passed)
        .is_some_and(|lines| lines.iter().any(|line| line.doubt))
}

/// Moves `down` lines, as near to `column` as the line allows. False when
/// that line is not known.
pub(crate) fn vertical(page: &mut Page, down: isize, column: usize) -> bool {
    let Some(line) = page.caret.line.checked_add_signed(down) else {
        return page.top;
    };
    if line >= page.lines.len() {
        return page.after == After::End;
    }
    page.caret.line = line;
    page.follow = true;
    let Some(text) = page.line().filter(|line| line.known) else {
        return false;
    };
    page.caret.at = if column == usize::MAX {
        text.len()
    } else {
        text.at_column(column)
    };
    true
}

/// The indent of the line where the block that `close` ends was opened.
fn block_indent(page: &Page, close: char) -> Option<usize> {
    let open = match close {
        ')' => '(',
        ']' => '[',
        _ => '{',
    };
    let mut depth = 0;
    for line in page.lines.get(..page.caret.line)?.iter().rev() {
        if !line.known || line.cut {
            return None;
        }
        for at in (0..line.len()).rev() {
            match line.first_char(at) {
                Some(c) if c == close => depth += 1,
                Some(c) if c == open && depth == 0 => return Some(line.indent()),
                Some(c) if c == open => depth -= 1,
                _ => {}
            }
        }
    }
    None
}

/// What stands above a new line made behind the first `at` glyphs.
fn above(line: &Text, at: usize) -> Above {
    let shown = line.as_string(at);
    let text = shown.trim();
    let next = line.first_char(at);
    let last = text.chars().next_back();
    let pairs = [('(', ')'), ('[', ']'), ('{', '}')];
    if pairs.iter().any(|&(a, b)| last == Some(a) && next == Some(b)) {
        return Above::Between;
    }
    if let Some(c @ (':' | '{' | '(' | '[' | '\\' | '>')) = last {
        return Above::Ends(c);
    }
    let first = text.split_whitespace().next().unwrap_or("");
    if matches!(first, "return" | "break" | "continue" | "pass" | "raise") {
        return Above::Leaves;
    }
    match first.chars().next() {
        Some(c @ ('#' | '/' | '*' | '"' | '-' | '>' | '%' | ';')) => Above::Leader(c),
        _ => Above::Plain,
    }
}
