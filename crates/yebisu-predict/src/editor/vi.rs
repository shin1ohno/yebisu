//! The commands of a vi: as many as people use between two insertions.
//! Every other command leaves the text unknown until the next screen.

use super::{
    habits::Act,
    look::{doubtful, vertical},
    motion::{Reach, complete, object, reach},
    text::{Page, Place, Text, class},
    view::{Mode, Register, Stepper, View},
};
use crate::{Key, Named, line::Glyph};

/// Commands that wait for one more key.
const WAITING: &str = "m'`@qzZ[]\"g";

/// A command taken apart.
struct Parts {
    count: Option<usize>,
    verb: char,
    /// What follows the verb: a motion, or the character it waits for.
    rest: Vec<char>,
}

fn number(keys: &[char]) -> (Option<usize>, &[char]) {
    let digits = keys
        .iter()
        .enumerate()
        .take_while(|(at, c)| c.is_ascii_digit() && (*at > 0 || **c != '0'))
        .count();
    let (count, rest) = keys.split_at(digits);
    let text: String = count.iter().collect();
    (text.parse().ok(), rest)
}

fn parts(keys: &[char]) -> Option<Parts> {
    let (count, rest) = number(keys);
    let (&verb, rest) = rest.split_first()?;
    Some(Parts {
        count,
        verb,
        rest: rest.to_vec(),
    })
}

impl Stepper<'_> {
    pub(crate) fn normal(&mut self, view: &mut View, key: &Key) {
        let c = match key {
            Key::Text(text) => {
                let mut chars = text.chars();
                match (chars.next(), chars.next()) {
                    (Some(c), None) => c,
                    _ => return self.lose(view, Mode::Unknown),
                }
            }
            Key::Named(Named::Esc, _) => {
                view.partial.clear();
                view.anchor = None;
                view.mode = Mode::Normal;
                return;
            }
            Key::Named(name, mods) if mods.is_none() => {
                let same = match name {
                    Named::Left | Named::Backspace => 'h',
                    Named::Down => 'j',
                    Named::Up => 'k',
                    Named::Right => 'l',
                    Named::Home => '0',
                    Named::End => '$',
                    Named::Delete => 'x',
                    Named::Enter => '+',
                    _ => return self.lose(view, view.mode),
                };
                if matches!(name, Named::Left | Named::Right | Named::Up | Named::Down) {
                    self.acts.push(Act::Arrow);
                    if self.habits.raw_arrows {
                        view.page = None;
                        return self.lose(view, Mode::Insert);
                    }
                }
                same
            }
            Key::Chord('w', mods) if mods.ctrl => {
                view.partial = "\u{17}".to_owned();
                return;
            }
            Key::Chord('c' | '[', mods) if mods.ctrl => {
                view.partial.clear();
                view.mode = Mode::Normal;
                return;
            }
            Key::Chord(_, mods) if mods.ctrl => return self.lose(view, view.mode),
            _ => return self.lose(view, Mode::Unknown),
        };
        view.partial.push(c);
        let keys: Vec<char> = view.partial.chars().collect();
        if keys.first() == Some(&'\u{17}') {
            // Another window: the next screen tells which.
            return self.lose(view, Mode::Normal);
        }
        if let Mode::Visual { lines } = view.mode {
            return self.visual(view, &keys, lines);
        }
        let Some(parts) = parts(&keys) else {
            return;
        };
        if self.command(view, &parts) {
            view.partial.clear();
        }
    }

    /// Does a command once it is complete; false while it is not.
    fn command(&mut self, view: &mut View, parts: &Parts) -> bool {
        let Parts { count, verb, rest } = parts;
        let times = count.unwrap_or(1);
        self.acts.push(Act::Command(*verb));
        match verb {
            ':' | '/' | '?' => {
                self.ask(view, *verb);
                if count.is_some() {
                    view.entry = None;
                }
            }
            'i' | 'I' | 'a' | 'A' | 'o' | 'O' => self.begin(view, *verb, times > 1),
            'R' => {
                view.mode = Mode::Replace;
                view.begun = view.page.as_ref().map(|page| page.caret);
            }
            'v' | 'V' => {
                view.anchor = view.page.as_ref().map(|page| page.caret);
                view.mode = Mode::Visual {
                    lines: *verb == 'V',
                };
            }
            'x' | 'X' | 'D' | 'C' | 's' | 'S' | 'Y' => {
                let (operator, motion) = match verb {
                    'x' => ('d', 'l'),
                    'X' => ('d', 'h'),
                    'D' => ('d', '$'),
                    'C' => ('c', '$'),
                    's' => ('c', 'l'),
                    'S' => ('c', 'c'),
                    // Neovim yanks to the end of the line.
                    _ => {
                        view.register = None;
                        return true;
                    }
                };
                self.operate(view, operator, &[motion], times);
            }
            'd' | 'c' | 'y' => {
                let (more, motion) = number(rest);
                if !complete(motion, *verb) {
                    return false;
                }
                self.operate(view, *verb, motion, times * more.unwrap_or(1));
            }
            'p' | 'P' => self.put(view, *verb == 'p', times),
            'J' => self.join(view, times),
            'r' => {
                let Some(&c) = rest.first() else { return false };
                self.replace(view, c, times);
            }
            'u' if times == 1 => self.undo(view),
            '~' | '.' | 'u' | 'U' | '&' | '*' | '#' | 'n' | 'N' => self.lose(view, Mode::Normal),
            '>' | '<' | '=' | '!' => {
                if !complete(rest, *verb) {
                    return false;
                }
                let mode = if *verb == '!' {
                    Mode::Unknown
                } else {
                    Mode::Normal
                };
                self.lose(view, mode);
            }
            'g' if rest.first() == Some(&'g') => {
                self.go(view, &['g', 'g'], *count);
            }
            'g' if matches!(rest.first(), Some('i' | 'I')) => self.lose(view, Mode::Insert),
            'Z' if rest.first().is_some() => self.lose(view, Mode::Unknown),
            '"' => {
                // A named register: the command itself follows.
                let Some((_, command)) = rest.split_first() else {
                    return false;
                };
                let Some(inner) = self::parts(command) else {
                    return false;
                };
                let done = self.command(view, &inner);
                if done && matches!(inner.verb, 'p' | 'P') {
                    view.page = None;
                }
                view.register = None;
                return done;
            }
            _ if WAITING.contains(*verb) => {
                if rest.is_empty() {
                    return false;
                }
                let mode = if *verb == '@' {
                    Mode::Unknown
                } else {
                    Mode::Normal
                };
                if !matches!(verb, 'm' | 'q') {
                    self.lose(view, mode);
                }
            }
            _ => {
                let mut motion = vec![*verb];
                motion.extend(rest);
                if !complete(&motion, 'g') {
                    return false;
                }
                self.go(view, &motion, *count);
            }
        }
        true
    }

    /// Brings back the text before the last change, if the window has not
    /// moved since. An old vi would redo the change the second time.
    fn undo(&mut self, view: &mut View) {
        let last = view.undo.pop().filter(|_| self.habits.modern);
        let same = |old: &Page, now: &Page| old.lines.first() == now.lines.first();
        view.page = last
            .filter(|old| view.page.as_ref().is_some_and(|now| same(old, now)))
            .map(|page| {
                let mut page = Page::clone(&page);
                page.clamp();
                page
            });
        if view.page.is_none() {
            view.undo.clear();
        }
        view.goal = None;
    }

    /// `i a I A o O`.
    fn begin(&mut self, view: &mut View, verb: char, repeats: bool) {
        view.mode = Mode::Insert;
        view.repeats = repeats;
        view.goal = None;
        // `u` comes back to where a new line was asked for.
        if matches!(verb, 'o' | 'O') {
            view.remember();
        }
        let Some(page) = view.page.as_mut().filter(|page| page.sure()) else {
            view.page = None;
            view.begun = None;
            return;
        };
        let Some(line) = page.line().cloned() else {
            return;
        };
        let doubt = match verb {
            'A' | 'o' => line.doubt,
            'O' => page.near(-1).is_some_and(|line| line.doubt),
            _ => false,
        };
        match verb {
            'a' => page.caret.at = (page.caret.at + 1).min(line.len()),
            'A' => page.caret.at = line.len(),
            'I' => page.caret.at = line.indent(),
            'o' => {
                let prefix = self.prefix(&line, line.len(), Act::OpenLine);
                page.open(page.caret.line + 1, prefix);
            }
            'O' => {
                // As the line it is opened above, or as the line before that.
                let prefix = self.prefix(&line, line.indent(), Act::OpenLine);
                page.open(page.caret.line, prefix);
            }
            _ => {}
        }
        if doubt {
            self.acts.push(Act::Rows);
        }
        if line.cut && verb == 'A' {
            view.page = None;
            view.begun = None;
            return;
        }
        page.follow = true;
        view.begun = Some(page.caret);
        if !matches!(verb, 'o' | 'O') {
            view.remember();
        }
    }

    fn go(&mut self, view: &mut View, motion: &[char], count: Option<usize>) {
        let goal = view.goal;
        let visual = matches!(view.mode, Mode::Visual { .. });
        let first = *motion.first().unwrap_or(&' ');
        let Some(page) = view.page.as_mut().filter(|page| page.sure()) else {
            view.page = None;
            return;
        };
        let column = page.line().map(|line| line.column(page.caret.at));
        if matches!(first, 'j' | 'k') {
            let times = isize::try_from(count.unwrap_or(1)).unwrap_or(isize::MAX);
            let column =
                goal.unwrap_or_else(|| page.line().map_or(0, |line| line.column(page.caret.at)));
            let down = if first == 'j' { times } else { -times };
            if doubtful(page, down) {
                self.acts.push(Act::Rows);
            }
            if !vertical(page, down, column) {
                view.page = None;
                return;
            }
            page.clamp();
            view.goal = Some(column);
            return;
        }
        if let ('f' | 't' | 'F' | 'T', Some(&c)) = (first, motion.get(1)) {
            view.sought = Some((first, c));
        }
        let Some((place, _)) = reach(page, motion, count, view.sought, false) else {
            view.page = None;
            return;
        };
        page.caret = place;
        page.follow = true;
        if first == 'G' || first == 'g' {
            self.first_or_same(page, goal.or(column));
        }
        if !visual {
            // A selection may also take the end of the line.
            page.clamp();
        } else if first == '$' {
            page.caret.at = page.line().map_or(0, Text::len);
        }
        view.goal = (first == '$').then_some(usize::MAX);
        if first == '%' && page.line().is_none() {
            view.page = None;
        }
    }

    /// The caret's column after a command on whole lines.
    fn first_or_same(&mut self, page: &mut Page, goal: Option<usize>) {
        self.acts.push(Act::Start);
        page.caret.at = match (self.habits.starts, goal) {
            (false, Some(column)) if column != usize::MAX => {
                page.line().map_or(0, |line| line.at_column(column))
            }
            _ => page.line().map_or(0, Text::indent),
        };
        page.clamp();
    }

    fn operate(&mut self, view: &mut View, verb: char, motion: &[char], count: usize) {
        if verb != 'y' {
            view.remember();
        }
        let column = view
            .page
            .as_ref()
            .and_then(|page| page.line().map(|line| line.column(page.caret.at)));
        let Some(page) = view.page.as_mut().filter(|page| page.sure()) else {
            return self.lost(view, verb);
        };
        let from = page.caret;
        let target = if motion.first() == Some(&verb) {
            let line = from.line + count - 1;
            (line < page.lines.len()).then_some((Place { line, at: 0 }, Reach::Lines))
        } else {
            // `cw` on a word changes the word, not the blanks after it.
            let on_word = page
                .line()
                .is_some_and(|line| class(line.glyphs.get(from.at), true) != 0);
            let end = match motion {
                ['w'] if verb == 'c' && on_word => &['e'][..],
                ['W'] if verb == 'c' && on_word => &['E'],
                other => other,
            };
            object(page, end)
                .unwrap_or_else(|| {
                    let sought = view.sought;
                    reach(page, end, Some(count), sought, true).map(|(to, how)| (from, to, how))
                })
                .map(|(start, to, how)| {
                    page.caret = start;
                    (to, how)
                })
        };
        let from = page.caret;
        let Some((to, how)) = target else {
            return self.lost(view, verb);
        };
        let (mut start, mut end) = (from.min(to), from.max(to));
        if how == Reach::Lines {
            return self.operate_lines(view, verb, (start.line, end.line), column, false);
        }
        if how == Reach::With {
            end.at += 1;
        }
        if start.at == 0 && end.at == 0 && end.line > start.line && verb == 'd' {
            // `dw` on the last word of a line stops at its end.
            end.line -= 1;
            end.at = page.lines.get(end.line).map_or(0, |line| line.len());
        }
        start.at = start
            .at
            .min(page.lines.get(start.line).map_or(0, |line| line.len()));
        if verb == 'y' {
            page.caret = start;
            let mut copy = page.clone();
            view.register = copy
                .delete(start, end)
                .map(|text| Register { text, lines: false });
            return;
        }
        if verb == 'c' && start.line == end.line {
            self.acts.push(Act::Change);
            if self.habits.dollar && end.at > start.at {
                page.caret = start;
                page.stale = end.at - start.at;
                if let Some(line) = page.line_mut()
                    && let Some(last) = line.glyphs.get_mut(end.at - 1)
                {
                    let style = last.style;
                    let wide = last.width == 2;
                    *last = Glyph::new("$", style, false);
                    if wide {
                        line.glyphs
                            .insert(end.at - 1, Glyph::new(" ", style, false));
                        page.stale += 1;
                    }
                }
                view.mode = Mode::Insert;
                view.begun = Some(start);
                return;
            }
        }
        let Some(text) = page.delete(start, end) else {
            return self.lost(view, verb);
        };
        view.register = Some(Register { text, lines: false });
        view.goal = None;
        if verb == 'c' {
            view.mode = Mode::Insert;
            view.begun = Some(start);
        } else {
            page.clamp();
        }
    }

    fn operate_lines(
        &mut self,
        view: &mut View,
        verb: char,
        (from, to): (usize, usize),
        column: Option<usize>,
        anchored: bool,
    ) {
        let Some(page) = view.page.as_mut() else {
            return;
        };
        let unsure = page
            .lines
            .get(from.saturating_sub(1)..=to)
            .is_some_and(|lines| lines.iter().any(|line| line.doubt));
        // How much was copied shows only when it is put somewhere.
        if unsure && verb != 'y' {
            self.acts.push(Act::Rows);
        }
        let text = |page: &Page| {
            let lines = page.lines.get(from..=to)?;
            lines
                .iter()
                .all(|line| line.known && !line.cut)
                .then(|| lines.iter().map(|line| line.glyphs.clone()).collect())
        };
        let copied: Option<Vec<Vec<Glyph>>> = text(page);
        match verb {
            'y' => {
                if from < page.caret.line {
                    page.caret.line = from;
                    page.follow = true;
                }
                if anchored {
                    page.caret.at = 0;
                }
                view.register = copied
                    .filter(|_| !unsure)
                    .map(|text| Register { text, lines: true });
            }
            'c' => {
                // The first line stays, with its indent where that is kept.
                self.acts.push(Act::Change);
                let Some(line) = page.lines.get(from).cloned() else {
                    return self.lost(view, verb);
                };
                if copied.is_none() || self.habits.dollar {
                    return self.lost(view, verb);
                }
                let indent = if self.habits.indents {
                    line.indent()
                } else {
                    0
                };
                if line.indent() > 0 {
                    self.acts.push(Act::Indent);
                }
                if to > from && page.delete_lines(from + 1, to).is_none() {
                    return self.lost(view, verb);
                }
                page.caret = Place {
                    line: from,
                    at: indent,
                };
                if let Some(line) = page.line_mut() {
                    line.glyphs.truncate(indent);
                    line.auto = true;
                }
                view.register = copied.map(|text| Register { text, lines: true });
                view.mode = Mode::Insert;
                view.begun = Some(page.caret);
                view.goal = None;
            }
            _ => {
                let Some(text) = page.delete_lines(from, to) else {
                    return self.lost(view, verb);
                };
                view.register = Some(Register { text, lines: true });
                if page.sure() {
                    self.first_or_same(page, column);
                } else {
                    view.page = None;
                }
                view.goal = None;
            }
        }
    }

    /// An operator whose effect cannot be known.
    fn lost(&mut self, view: &mut View, verb: char) {
        let mode = if verb == 'c' {
            Mode::Insert
        } else {
            Mode::Normal
        };
        view.begun = None;
        view.register = None;
        self.lose(view, mode);
    }

    fn put(&mut self, view: &mut View, after: bool, count: usize) {
        self.acts.push(Act::Put);
        view.remember();
        let register = view.register.clone();
        let (Some(page), Some(register), 1) = (
            view.page.as_mut().filter(|page| page.sure()),
            register,
            count,
        ) else {
            view.page = None;
            return;
        };
        view.goal = None;
        if register.lines {
            let at = page.caret.line + usize::from(after);
            for (index, glyphs) in register.text.iter().enumerate() {
                page.open(at + index, glyphs.clone());
            }
            page.caret = Place { line: at, at: 0 };
            page.caret.at = page.line().map_or(0, Text::indent);
            page.clamp();
            return;
        }
        let [text] = register.text.as_slice() else {
            view.page = None;
            return;
        };
        if let Some(line) = page.line_mut() {
            line.auto = false;
        }
        if after {
            page.caret.at = (page.caret.at + 1).min(page.line().map_or(0, Text::len));
        }
        for glyph in text {
            page.insert(glyph.clone());
        }
        page.caret.at = page.caret.at.saturating_sub(1);
    }

    fn join(&mut self, view: &mut View, count: usize) {
        view.remember();
        let Some(page) = view.page.as_mut().filter(|page| page.sure()) else {
            view.page = None;
            return;
        };
        for _ in 1..count.max(2) {
            let Some(next) = page.near(1).filter(|line| line.known).cloned() else {
                view.page = None;
                return;
            };
            let end = page.line().map_or(0, Text::len);
            let ends = page
                .line()
                .and_then(|line| line.first_char(end.checked_sub(1)?));
            let rest: Vec<Glyph> = next.glyphs.iter().skip(next.indent()).cloned().collect();
            let bracket = rest.first().is_some_and(|glyph| glyph.sym.as_str() == ")");
            page.caret.at = end;
            page.lines.remove(page.caret.line + 1);
            if ends.is_some_and(|c| !c.is_whitespace()) && !bracket && !rest.is_empty() {
                page.insert(Glyph::new(" ", self.style, false));
            }
            if let Some(line) = page.line_mut() {
                line.glyphs.extend(rest);
                line.cut = next.cut;
            }
            page.caret.at = end;
            page.follow = true;
        }
        page.clamp();
        view.goal = None;
    }

    fn replace(&mut self, view: &mut View, c: char, count: usize) {
        view.remember();
        let Some(page) = view.page.as_ref().filter(|page| page.sure()) else {
            view.page = None;
            return;
        };
        let at = page.caret.at;
        if count != 1 || c.is_control() || page.line().is_none_or(|line| at >= line.len()) {
            view.page = None;
            return;
        }
        let mode = std::mem::replace(&mut view.mode, Mode::Replace);
        self.plain(view, c);
        view.mode = mode;
        if let Some(page) = view.page.as_mut() {
            page.caret.at = at;
        }
    }

    fn visual(&mut self, view: &mut View, keys: &[char], lines: bool) {
        let (count, rest) = number(keys);
        let Some(&first) = rest.first() else {
            return;
        };
        let anchor = view.anchor;
        match first {
            'v' | 'V' => {
                let now = first == 'V';
                view.mode = if now == lines {
                    view.anchor = None;
                    Mode::Normal
                } else {
                    Mode::Visual { lines: now }
                };
            }
            'o' => {
                if let (Some(page), Some(anchor)) = (view.page.as_mut(), anchor) {
                    view.anchor = Some(std::mem::replace(&mut page.caret, anchor));
                }
            }
            'd' | 'x' | 'c' | 's' | 'y' => {
                self.acts.push(Act::Command(first));
                let verb = match first {
                    'x' => 'd',
                    's' => 'c',
                    other => other,
                };
                self.operate_visual(view, verb, lines);
            }
            ':' => {
                view.anchor = None;
                self.ask(view, ':');
                // `'<,'>` stands there already.
                view.entry = None;
            }
            'I' | 'A' | 'C' | 'S' | 'R' => return self.lose(view, Mode::Unknown),
            'p' | 'P' | 'J' | '>' | '<' | '=' | '~' | 'u' | 'U' | '!' => {
                return self.lose(view, Mode::Normal);
            }
            _ => {
                if !complete(rest, 'v') {
                    return;
                }
                if matches!(first, 'i' | 'a') {
                    return self.lose(view, view.mode);
                }
                self.go(view, rest, count);
            }
        }
        view.partial.clear();
    }

    fn operate_visual(&mut self, view: &mut View, verb: char, lines: bool) {
        view.mode = Mode::Normal;
        let anchor = view.anchor.take();
        if verb != 'y' {
            // Where the caret comes back to depends on how it was selected.
            view.undo.clear();
        }
        let (Some(page), Some(anchor)) = (view.page.as_mut(), anchor) else {
            return self.lost(view, verb);
        };
        let (from, mut to) = (anchor.min(page.caret), anchor.max(page.caret));
        if lines {
            let column = page.line().map(|line| line.column(page.caret.at));
            return self.operate_lines(view, verb, (from.line, to.line), column, true);
        }
        let length = page.lines.get(to.line).map_or(0, |line| line.len());
        if to.at >= length {
            // It takes the line's end along.
            return self.lost(view, verb);
        }
        to.at = (to.at + 1).min(length);
        let mut copy = page.clone();
        let Some(text) = copy.delete(from, to) else {
            return self.lost(view, verb);
        };
        view.register = Some(Register { text, lines: false });
        view.goal = None;
        if verb == 'y' {
            page.caret = from;
            page.follow = true;
            return;
        }
        *page = copy;
        if verb == 'c' {
            view.mode = Mode::Insert;
            view.begun = Some(from);
        } else {
            page.clamp();
        }
    }
}
