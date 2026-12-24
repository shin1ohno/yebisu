//! What an editor shows and is about to do: the state that one key turns
//! into the next.

use super::{
    habits::{Above, Act, Habits, Kind},
    lay::{Area, follow, spans},
    look::{Code, above, block_indent, doubtful, ends_statement, vertical},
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
    /// What language the window shows.
    pub(crate) code: Code,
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
        let leaps = self.habits.leaps;
        let shift = page.shift;
        let gone = follow(page, &area, wrap, usize::from(least), spill, leaps);
        if page.shift != shift {
            self.acts.push(Act::Side);
        }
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

    pub(super) fn insert(&mut self, view: &mut View, key: &Key) {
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
            Key::Named(name, mods)
                if mods.is_none()
                    || *mods
                        == Mods {
                            shift: true,
                            ..Mods::NONE
                        } =>
            {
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
            Named::Left | Named::Right | Named::Up | Named::Down | Named::Home | Named::End => {
                self.arrow(view, name)
            }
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
        let area = self.area;
        let width = area.map_or(usize::MAX, |area| usize::from(area.width()));
        let nano = self.habits.kind == Kind::Nano;
        let slides = page.line().is_some_and(|line| {
            let end = line.column(line.len());
            nano && (end > width || line.column(page.caret.at) + 2 >= width)
        });
        if rows(page) != before || slides {
            self.acts.push(Act::Past);
        } else if page.line().is_some_and(|line| {
            let end = line.column(line.len());
            end > 0 && end % width == 0
        }) {
            // Where lines go on, the caret now stands on the next row.
            self.acts.push(Act::Full);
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
        let before = at.checked_sub(1).and_then(|at| page.line()?.first_char(at));
        let closer = matches!(c, ')' | ']' | '}' | '"' | '\'' | '`');
        if closer && next == Some(c) && page.stale == 0 {
            self.acts.push(Act::Skip(c));
            let open = match c {
                ')' => '(',
                ']' => '[',
                '}' => '{',
                quote => quote,
            };
            if self.habits.partner(open).is_some() {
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
        // Behind a letter a quote is an apostrophe or ends something.
        let ends = matches!(c, '"' | '\'' | '`') && before.is_some_and(char::is_alphanumeric);
        self.plain(view, c);
        if let Some(partner) = self.habits.partner(c).filter(|_| !ends)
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
        self.acts.push(Act::Dedent);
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
            let crossed = WIDTHS.iter().find(|&&width| {
                line.column(at) <= usize::from(width) && column > usize::from(width)
            });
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
            line.glyphs
                .get(index)
                .is_some_and(|glyph| glyph.sym.blank())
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

    pub(super) fn enter(&mut self, view: &mut View) {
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
        let above = match above(line, at) {
            Above::Plain if self.code.braces && !ends_statement(line, at) => Above::Open,
            above => above,
        };
        // Taking over an indent also drops the blanks that would move down.
        // Under a closing bracket the bracket decides, not the line above.
        let trims = line.glyphs.get(at).is_some_and(|glyph| glyph.sym.blank());
        let closes = matches!(above, Above::Closes | Above::Between);
        if !closes && (columns > 0 || trims && self.habits.kind.vi()) {
            self.acts.push(Act::Indent);
        }
        let settled = self.habits.seen(Act::Indent) && !self.habits.indents;
        // The window itself shows how deep a block is here.
        let example = match above {
            _ if !self.habits.indents || self.habits.after.contains_key(&above) => None,
            Above::Ends(c) => self.code.block(c),
            Above::Leaves => self.code.bare().map(|more| -more),
            _ => None,
        };
        if let Some(more) = example {
            self.acts.push(Act::Block(above, more));
        } else if above != Above::Plain && !settled {
            self.acts.push(act(above));
        }
        if !self.habits.indents {
            return Vec::new();
        }
        let learned = self.habits.after.get(&above).copied();
        let more = example.or(learned).unwrap_or(0);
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

    pub(super) fn backspace(&mut self, view: &mut View) {
        let begun = view.begun;
        let Some(page) = view.page.as_mut().filter(|page| page.sure()) else {
            view.page = None;
            return;
        };
        view.goal = None;
        let Place { line: row, at } = page.caret;
        if begun.is_none() && self.habits.kind.vi() {
            self.acts.push(Act::EraseStart);
        }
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
        let unit = self
            .code
            .bare()
            .and_then(|more| u8::try_from(more).ok())
            .filter(|_| habits.smart() && !habits.seen(Act::EraseIndent));
        let stale = page.stale;
        let Some(line) = page.line_mut() else { return };
        let (before, next) = (line.first_char(at - 1), line.first_char(at));
        let pair = before.and_then(|c| habits.partner(c));
        let mut count = 1;
        if pair.is_some() && pair == next {
            self.acts.push(Act::ErasePair);
            line.glyphs.remove(at);
        } else if line.indent() >= at {
            let stop = match unit {
                Some(unit) => usize::from(unit),
                None if habits.erases_tab => usize::from(habits.tab),
                None => 1,
            };
            if let Some(unit) = unit {
                self.acts.push(Act::Unindent(unit));
            } else if at > 1 {
                self.acts.push(Act::EraseIndent);
            }
            count = at - (at - 1) / stop.max(1) * stop.max(1);
        } else if !line
            .glyphs
            .get(at - 1)
            .is_some_and(|glyph| glyph.sym.blank())
            || next.is_some()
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

    pub(super) fn delete(&mut self, view: &mut View) {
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

    pub(super) fn tab(&mut self, view: &mut View) {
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

    pub(super) fn arrow(&mut self, view: &mut View, name: Named) {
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
                let column = view
                    .goal
                    .unwrap_or_else(|| page.line().map_or(0, |line| line.column(page.caret.at)));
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
}
