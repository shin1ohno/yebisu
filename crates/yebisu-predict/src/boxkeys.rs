//! What an editing key does inside an agent's input box: each program's own
//! rules, exact for the keys listed here and silent for every other.

use crate::{
    Key, Mods, Named, Style,
    apply::State,
    learn::Edit,
    line::{Glyph, Line},
    wrap::{self, NEWLINE, Rows, Rule},
};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthChar;

/// The longest single-line paste a box shows as text; longer ones fold.
const MAX_PASTE: usize = 600;
/// What Codex treats as word separators beside the breaks Unicode gives.
const SEPARATORS: &str = "`~!@#$%^&*()-=+[{]}\\|;:'\",.<>/?";

/// How a box fills its rows, which names the program's rules for keys too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Manner {
    pub(crate) rule: Rule,
    pub(crate) width: u16,
    /// Claude Code up to about 2.1.55, told by its cursor: hidden below the
    /// box instead of on the caret. It knows fewer keys.
    pub(crate) old: bool,
    /// Only the first row is understood: Claude Code's view of its agents
    /// goes on at column 0 and one column further right.
    pub(crate) single: bool,
    /// Codex up to about 0.132, told by a caret behind a full row: newer
    /// ones open an empty row for it. What it does then is not known.
    pub(crate) packed: bool,
}

impl Manner {
    /// The text on rows, if this box's rule is known for it.
    pub(crate) fn rows(&self, text: &[Glyph]) -> Option<Rows> {
        let rows = wrap::rows(text, self.rule, self.width)?;
        let full = |(glyph, place): (&Glyph, &Option<(u16, u16)>)| {
            place.is_some_and(|(x, _)| x + u16::from(glyph.width) >= self.width)
        };
        let known = !(self.single && rows.count > 1)
            && !(self.packed && text.iter().zip(&rows.glyphs).any(full));
        known.then_some(rows)
    }
}

/// The kind of edit and its result; no result for a key whose effect only
/// the program knows.
pub(crate) fn press(
    state: &State,
    key: &Key,
    manner: Manner,
    style: Style,
) -> (Option<Edit>, Option<State>) {
    let inside = !state.line.at_end();
    match key {
        // Codex opens its help beside the box and leaves the box alone.
        Key::Text(text)
            if text == "?" && manner.rule == Rule::Breaks && state.line.glyphs.is_empty() =>
        {
            (Some(Edit::Choose), Some(state.clone()))
        }
        Key::Text(text) => typed(state, text, style, None),
        Key::Paste(text) if text.chars().count() <= MAX_PASTE => {
            // Claude Code shows up to three pasted lines, and folds more.
            let lines = text.matches('\n').count();
            if manner.rule == Rule::Words && (lines > 2 || lines > 0 && manner.old) {
                return (Some(Edit::Paste), None);
            }
            typed(state, text, style, Some(Edit::Paste))
        }
        Key::Named(name, mods) => match named(*name, *mods, inside, manner.rule) {
            Some(edit) => changed_as(state, edit, manner),
            None => (None, None),
        },
        Key::Chord(c, mods) => match chord(*c, *mods, inside) {
            Some(edit) => changed_as(state, edit, manner),
            None => (None, None),
        },
        Key::Paste(_) | Key::Other => (None, None),
    }
}

/// Characters both programs, the terminal and this engine give the same
/// width. Emoji and their joiners are left to the program.
fn known_width(c: char) -> Option<u8> {
    let plain = matches!(c, '★' | '☆' | '\u{2669}'..='\u{266f}' | '✓' | '✗');
    let emoji = !plain
        && matches!(c,
        '\u{a9}' | '\u{ae}' | '\u{203c}' | '\u{2049}' | '\u{2122}' | '\u{2139}'
        | '\u{2194}'..='\u{2199}' | '\u{21a9}'..='\u{21aa}' | '\u{231a}'..='\u{23ff}'
        | '\u{24c2}' | '\u{25aa}'..='\u{25ab}' | '\u{25b6}' | '\u{25c0}'
        | '\u{25fb}'..='\u{25fe}' | '\u{2600}'..='\u{2604}' | '\u{2607}'..='\u{27bf}'
        | '\u{2934}'..='\u{2935}' | '\u{2b00}'..='\u{2bff}' | '\u{3030}' | '\u{303d}'
        | '\u{3297}' | '\u{3299}' | '\u{fe00}'..='\u{fe0f}' | '\u{ff9e}'..='\u{ff9f}'
        | '\u{1f000}'..);
    let width = c
        .width()
        .filter(|width| !emoji && (1..=2).contains(width))?;
    u8::try_from(width).ok()
}

fn typed(
    state: &State,
    text: &str,
    style: Style,
    kind: Option<Edit>,
) -> (Option<Edit>, Option<State>) {
    let line = &state.line;
    let mut chars = text.chars();
    let Some(first) = chars.next() else {
        return (None, None);
    };
    let start = line.caret == 0;
    // At the start of the text these switch the box's mode or open a panel.
    let switches = start && matches!(first, '!' | '?' | '#' | '&');
    let edit = kind.unwrap_or(match first {
        _ if switches => Edit::First(first.into()),
        '\n' => Edit::Newline,
        _ if !line.at_end() => Edit::InsertInside,
        c if c.width() == Some(2) => Edit::Wide,
        _ => Edit::Insert,
    });
    let mut next = edited(state);
    if switches && kind.is_none() && first == '!' {
        // An empty box only changes its mark.
        let empty = line.glyphs.is_empty() && line.mode.is_none();
        next.line.mode = Some(first);
        return (Some(edit), empty.then_some(next));
    }
    if switches && (kind.is_some() || first == '?') {
        return (Some(edit), None);
    }
    for c in text.chars() {
        let mut glyph = Glyph::new(c.encode_utf8(&mut [0; 4]), style, true);
        if c == '\n' {
            glyph.width = 0;
        } else {
            let Some(width) = known_width(c) else {
                return (Some(edit), None);
            };
            glyph.width = width;
        }
        next.line.insert(glyph);
    }
    (Some(edit), Some(next))
}

/// The state with an edited text: a placeholder or suggestion goes.
fn edited(state: &State) -> State {
    let mut next = state.clone();
    next.ghost.clear();
    next.line.goal = None;
    next.line.escaped = false;
    next.line.foreign &= !next.line.glyphs.is_empty();
    next
}

fn named(name: Named, mods: Mods, inside: bool, rule: Rule) -> Option<Edit> {
    if mods.other {
        return None;
    }
    let word = mods.ctrl || mods.alt;
    Some(match name {
        Named::Backspace if word => Edit::KillPart,
        Named::Backspace if inside => Edit::BackspaceInside,
        Named::Backspace => Edit::Backspace,
        Named::Delete if word && rule == Rule::Breaks => Edit::KillNext,
        Named::Delete if !word => Edit::Delete,
        Named::Left if word => Edit::WordLeft,
        Named::Right if word => Edit::WordRight,
        _ if word || mods.shift => return None,
        Named::Left => Edit::MoveLeft,
        Named::Right => Edit::MoveRight,
        Named::Home => Edit::RowStart,
        Named::End => Edit::RowEnd,
        Named::Up => Edit::RowUp,
        Named::Down => Edit::RowDown,
        _ => return None,
    })
}

fn chord(c: char, mods: Mods, inside: bool) -> Option<Edit> {
    if mods.other || mods.shift || mods.ctrl == mods.alt {
        return None;
    }
    Some(match (c, mods.ctrl) {
        ('a', true) => Edit::Home,
        ('b', true) => Edit::MoveLeft,
        ('d', true) if inside => Edit::Delete,
        ('e', true) => Edit::End,
        ('f', true) => Edit::MoveRight,
        ('h', true) if inside => Edit::BackspaceInside,
        ('h', true) => Edit::Backspace,
        ('k', true) => Edit::KillEnd,
        ('n', true) => Edit::RowDown,
        ('p', true) => Edit::RowUp,
        ('u', true) => Edit::KillStart,
        ('w', true) => Edit::KillWord,
        ('b', false) => Edit::WordLeft,
        ('d', false) => Edit::KillNext,
        ('f', false) => Edit::WordRight,
        _ => return None,
    })
}

/// The change, under a kind of its own where versions that look alike differ:
/// End on a row broken at a blank (before and after about 2.1.340), and word
/// keys (2.1.270), which used to go to the start of the next word and to take
/// `it's` for one word and `(a` for two.
fn changed_as(state: &State, edit: Edit, manner: Manner) -> (Option<Edit>, Option<State>) {
    let mut next = changed(state, edit, manner);
    // A key that would stop inside a chip does something else.
    let inside = |at: usize| {
        chips(&state.line)
            .iter()
            .any(|chip| chip.0 < at && at < chip.1)
    };
    let same = |next: &State| next.line.glyphs.len() == state.line.glyphs.len();
    if next
        .as_ref()
        .is_some_and(|next| same(next) && inside(next.line.caret))
    {
        return (Some(edit), None);
    }
    let kills = matches!(
        edit,
        Edit::KillEnd | Edit::KillNext | Edit::KillPart | Edit::KillStart | Edit::KillWord
    );
    if let Some(next) = next.as_mut().filter(|_| kills) {
        next.line.killed = true;
    }
    let Some(after) = next.as_ref().filter(|_| manner.rule == Rule::Words) else {
        return (Some(edit), next);
    };
    let line = &state.line;
    let kind = match edit {
        Edit::RowEnd
            if !manner.old
                && blank_at(line, after.line.caret)
                && !newline_at(line, after.line.caret) =>
        {
            Edit::RowBreak
        }
        Edit::WordRight | Edit::KillNext => Edit::NewWords,
        Edit::WordLeft | Edit::KillPart if inner_mark(line, after.line.caret) => Edit::NewWords,
        Edit::KillWord if !plain_word(line, after.line.caret) => Edit::NewWords,
        _ => edit,
    };
    (Some(kind), next)
}

/// Between `from` and the caret, or right beside it, stands a mark that
/// newer versions end a word at and older ones do not (`it's`, `1,0.5`).
fn inner_mark(line: &Line, from: usize) -> bool {
    let word =
        |at: Option<usize>| at.and_then(|at| line.glyphs.get(at)).map(class) == Some(Class::Word);
    (from.saturating_sub(1)..(line.caret + 1).min(line.glyphs.len())).any(|at| {
        let mark = line.glyphs.get(at).map_or("", |glyph| glyph.sym.as_str());
        let (before, after) = (word(at.checked_sub(1)), word(Some(at + 1)));
        match mark {
            "_" => before || after,
            "'" | "." | "," | ":" | ";" | "’" | "·" => before && after,
            _ => false,
        }
    })
}

/// Only letters and blanks stand between `from` and the caret.
fn plain_word(line: &Line, from: usize) -> bool {
    let plain = |glyph: &Glyph| matches!(class(glyph), Class::Word | Class::Blank);
    line.glyphs
        .get(from..line.caret)
        .is_some_and(|gone| gone.iter().all(plain))
}

fn changed(state: &State, edit: Edit, manner: Manner) -> Option<State> {
    let line = &state.line;
    let at = line.caret.min(line.glyphs.len());
    let end = line.glyphs.len();
    let rule = manner.rule;
    // A key with nothing to act on leaves the box as it is, but not a
    // suggestion: that may be accepted.
    let idle = || state.ghost.is_empty().then(|| state.clone());
    let jump = |to: usize| moved(state, to, None);
    let kill = |from: usize, to: usize| cut(state, from, to);
    match edit {
        Edit::Backspace if end == 0 => match line.mode {
            Some('!') => {
                let mut next = edited(state);
                next.line.mode = None;
                Some(next)
            }
            Some(_) => None,
            None => Some(state.clone()),
        },
        // In another mode it could leave the mode.
        Edit::Backspace | Edit::BackspaceInside if at == 0 => {
            idle().filter(|_| line.mode.is_none())
        }
        Edit::Backspace | Edit::BackspaceInside => kill(chip_before(line, at), at),
        Edit::Delete if at == end => idle(),
        Edit::Delete => kill(at, chip_after(line, at)),
        // In an empty box it opens the list of agents.
        Edit::MoveLeft if at == 0 => idle().filter(|_| end > 0),
        Edit::MoveLeft => jump(chip_before(line, at)),
        Edit::MoveRight if at == end => idle(),
        Edit::MoveRight => jump(chip_after(line, at)),
        Edit::WordLeft => jump(word_left(line, rule)?),
        Edit::WordRight if at == end => idle(),
        Edit::WordRight => jump(word_right(line, rule)?),
        Edit::KillPart => kill(word_left(line, rule)?, at),
        Edit::KillWord if rule == Rule::Words => kill(blank_left(line), at),
        Edit::KillWord => kill(word_left(line, rule)?, at),
        Edit::KillNext if at == end => idle(),
        Edit::KillNext => kill(at, word_right(line, rule)?),
        // Old versions take Ctrl+A and Ctrl+E for Home and End.
        Edit::Home if manner.old => changed(state, Edit::RowStart, manner),
        Edit::End if manner.old => changed(state, Edit::RowEnd, manner),
        Edit::Home => jump(match (line_start(line, at), rule) {
            (start, Rule::Breaks) if start == at => line_start(line, at.saturating_sub(1)),
            (start, _) => start,
        }),
        Edit::End => jump(match (line_end(line, at), rule) {
            (stop, Rule::Breaks) if stop == at && at < end => line_end(line, at + 1),
            (stop, _) => stop,
        }),
        Edit::RowStart if rule == Rule::Breaks => jump(line_start(line, at)),
        Edit::RowEnd if rule == Rule::Breaks => jump(line_end(line, at)),
        Edit::RowStart => {
            let rows = laid(line, manner)?;
            let y = rows.carets.get(at)?.1;
            // A second press goes on to the row before.
            jump(match row_start(&rows, y)? {
                start if start == at && y > 0 => row_start(&rows, y - 1)?,
                start => start,
            })
        }
        Edit::RowEnd => {
            let rows = laid(line, manner)?;
            let (x, y) = *rows.carets.get(at)?;
            if manner.old {
                // Old versions step over the blank the row was broken at.
                let stop = row_end(line, &rows, y)?.1;
                return jump(match stop == at && y + 1 < rows.count {
                    true => row_end(line, &rows, y + 1)?.1,
                    false => stop,
                });
            }
            // A second press goes on to the next row, but not the first one
            // after an up or down that stopped short on this row.
            let short = line.goal.is_some_and(|goal| goal > x);
            jump(match row_end(line, &rows, y)?.0 {
                stop if stop == at && !short && y + 1 < rows.count => {
                    row_end(line, &rows, y + 1)?.0
                }
                stop => stop,
            })
        }
        Edit::KillStart if at == 0 => idle(),
        Edit::KillStart if newline_at(line, at - 1) => kill(at - 1, at),
        Edit::KillStart if rule == Rule::Breaks => kill(line_start(line, at), at),
        Edit::KillStart => {
            let rows = laid(line, manner)?;
            let y = rows.carets.get(at)?.1;
            // At the start of a continued row, the whole row before it goes.
            let start = match row_start(&rows, y)? {
                start if start == at => row_start(&rows, y.checked_sub(1)?)?,
                start => start,
            };
            kill(start.min(at), at)
        }
        Edit::KillEnd if at == end => idle(),
        Edit::KillEnd if newline_at(line, at) => kill(at, at + 1),
        Edit::KillEnd if rule == Rule::Breaks => kill(at, line_end(line, at)),
        Edit::KillEnd => {
            let rows = laid(line, manner)?;
            let y = rows.carets.get(at)?.1;
            kill(at, row_end(line, &rows, y)?.1.max(at))
        }
        Edit::RowUp => vertical(state, manner, false),
        Edit::RowDown => vertical(state, manner, true),
        _ => None,
    }
}

/// The folded pastes and pictures both programs show as `[Pasted …]` and
/// `[Image …]` and treat as one letter: their starts and ends.
fn chips(line: &Line) -> Vec<(usize, usize)> {
    let symbol = |at: usize| line.glyphs.get(at).map_or("", |glyph| glyph.sym.as_str());
    let starts = |at: usize, word: &str| {
        word.chars()
            .enumerate()
            .all(|(offset, c)| symbol(at + offset).chars().eq([c]))
    };
    let mut chips = Vec::new();
    for start in 0..line.glyphs.len() {
        if symbol(start) == "["
            && (starts(start, "[Pasted ") || starts(start, "[Image #"))
            && let Some(end) = (start..line.glyphs.len()).find(|&at| symbol(at) == "]")
        {
            chips.push((start, end + 1));
        }
    }
    chips
}

/// Where the letter or chip before `at` starts.
fn chip_before(line: &Line, at: usize) -> usize {
    let chip = chips(line)
        .into_iter()
        .find(|chip| chip.0 < at && at <= chip.1);
    chip.map_or(at - 1, |chip| chip.0)
}

/// Where the letter or chip after `at` ends.
fn chip_after(line: &Line, at: usize) -> usize {
    let chip = chips(line)
        .into_iter()
        .find(|chip| chip.0 <= at && at < chip.1);
    chip.map_or(at + 1, |chip| chip.1)
}

fn moved(state: &State, to: usize, goal: Option<u16>) -> Option<State> {
    let mut next = state.clone();
    next.line.goal = goal;
    next.line.escaped = false;
    let at = state.line.caret;
    let crossed = state.line.glyphs.get(at.min(to)..at.max(to))?;
    // What stands at a row's end on a screen read afresh may be a blank or
    // a newline: a move over it cannot be counted.
    if crossed.iter().any(wrap::is_doubtful) {
        return None;
    }
    next.line.caret = to;
    Some(next)
}

fn cut(state: &State, from: usize, to: usize) -> Option<State> {
    let mut next = edited(state);
    let gone: Vec<Glyph> = next.line.glyphs.drain(from..to).collect();
    if gone.iter().any(wrap::is_doubtful) {
        return None;
    }
    // Another number of lines changes Claude Code's hint too.
    next.line.killed |= gone.iter().any(wrap::is_newline);
    next.line.caret = from;
    Some(next)
}

fn newline_at(line: &Line, at: usize) -> bool {
    line.glyphs.get(at).is_some_and(wrap::is_newline)
}

fn line_start(line: &Line, at: usize) -> usize {
    (0..at)
        .rev()
        .find(|&before| newline_at(line, before))
        .map_or(0, |before| before + 1)
}

fn line_end(line: &Line, at: usize) -> usize {
    (at..line.glyphs.len())
        .find(|&here| newline_at(line, here))
        .unwrap_or(line.glyphs.len())
}

fn laid(line: &Line, manner: Manner) -> Option<Rows> {
    manner.rows(&line.glyphs)
}

/// Where row `y` starts: after the blanks it swallowed.
fn row_start(rows: &Rows, y: u16) -> Option<usize> {
    rows.carets.iter().rposition(|place| *place == (0, y))
}

/// Where Claude Code's End key goes on row `y`, and where its Ctrl+K stops:
/// they differ by the blank at which the row was broken.
fn row_end(line: &Line, rows: &Rows, y: u16) -> Option<(usize, usize)> {
    let on = |place: &Option<(u16, u16)>| place.is_some_and(|place| place.1 == y);
    let Some(last) = rows.glyphs.iter().rposition(on) else {
        let only = rows.carets.iter().rposition(|place| place.1 == y)?;
        return Some((only, only));
    };
    let next = last + 1;
    let broken = next < line.glyphs.len() && !newline_at(line, next);
    if broken && blank_at(line, last) {
        Some((last, next))
    } else {
        Some((next, next))
    }
}

/// Up on the first row, or down on the last. Claude Code goes up into the
/// history from anywhere, and not down unless it came from there. Codex goes
/// to the text's start or end, but on through the history from either end of
/// a message that came from there.
fn at_the_edge(state: &State, rule: Rule, down: bool) -> Option<State> {
    let line = &state.line;
    let end = line.glyphs.len();
    match rule {
        _ if end == 0 => None,
        Rule::Words => (down && !line.foreign).then(|| state.clone()),
        Rule::Breaks if line.foreign && (line.caret == 0 || line.caret == end) => None,
        Rule::Breaks => moved(state, if down { end } else { 0 }, None),
    }
}

/// Up or down one row, keeping the column a run of such keys started from.
fn vertical(state: &State, manner: Manner, down: bool) -> Option<State> {
    let line = &state.line;
    // Such a text opens a menu, which takes the key.
    let menu = |glyph: &Glyph| matches!(glyph.sym.as_str(), "@" | "$");
    let slash = line.glyphs.first().is_some_and(|g| g.sym.as_str() == "/");
    if slash || line.glyphs.iter().any(menu) || !state.ghost.is_empty() {
        return None;
    }
    let rows = laid(line, manner)?;
    let (x, y) = *rows.carets.get(line.caret)?;
    let edge = if down { y + 1 == rows.count } else { y == 0 };
    if edge {
        // Old versions go to the text's start or end first, and it was not
        // seen when they go on into the history.
        return if manner.old {
            None
        } else {
            at_the_edge(state, manner.rule, down)
        };
    }
    let to = if down { y + 1 } else { y - 1 };
    let goal = line.goal.unwrap_or(x);
    let on: Vec<usize> = (0..rows.carets.len())
        .filter(|&at| rows.carets.get(at).is_some_and(|place| place.1 == to))
        .collect();
    let column = |at: &usize| rows.carets.get(*at).map_or(0, |place| place.0);
    let found = on.iter().copied().rfind(|at| column(at) <= goal)?;
    moved(state, found, Some(goal))
}

fn class(glyph: &Glyph) -> Class {
    let mut chars = glyph.sym.as_str().chars();
    match chars.next() {
        Some(c) if c.is_whitespace() => Class::Blank,
        // The program cuts these into words with a dictionary.
        Some(c) if c.width() == Some(2) => Class::Unknown,
        Some(c) if c.is_alphanumeric() => Class::Word,
        _ => Class::Other,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    Blank,
    Word,
    Other,
    Unknown,
}

/// Back over blanks, then over anything else.
fn blank_left(line: &Line) -> usize {
    let blank = |at: usize| line.glyphs.get(at).map(class) == Some(Class::Blank);
    let mut at = line.caret;
    while at > 0 && blank(at - 1) {
        at -= 1;
    }
    while at > 0 && !blank(at - 1) {
        at -= 1;
    }
    at
}

fn word_left(line: &Line, rule: Rule) -> Option<usize> {
    if rule == Rule::Breaks {
        return Some(piece_left(line));
    }
    let class = |at: usize| line.glyphs.get(at).map(class);
    let mut at = line.caret;
    while at > 0 && matches!(class(at - 1), Some(Class::Blank | Class::Other)) {
        at -= 1;
    }
    while at > 0 && class(at - 1) == Some(Class::Word) {
        at -= 1;
    }
    let unsure = at > 0 && class(at - 1) == Some(Class::Unknown);
    (!unsure).then_some(at)
}

fn word_right(line: &Line, rule: Rule) -> Option<usize> {
    if rule == Rule::Breaks {
        return Some(piece_right(line));
    }
    let class = |at: usize| line.glyphs.get(at).map(class);
    let mut at = line.caret;
    while matches!(class(at), Some(Class::Blank | Class::Other)) {
        at += 1;
    }
    while class(at) == Some(Class::Word) {
        at += 1;
    }
    (class(at) != Some(Class::Unknown)).then_some(at)
}

fn blank_at(line: &Line, at: usize) -> bool {
    line.glyphs.get(at).map(class) == Some(Class::Blank)
}

/// Codex's words: the pieces of a run without blanks, cut where Unicode ends
/// a word and where separators meet other characters; separators in a row
/// are one piece. Returned as (start, is separators) with the run's end.
fn pieces(line: &Line, from: usize, to: usize) -> Vec<(usize, bool)> {
    let mut text = String::new();
    let mut starts = Vec::new();
    for glyph in line.glyphs.get(from..to).unwrap_or_default() {
        starts.push(text.len());
        text.push_str(glyph.sym.as_str());
    }
    let mut pieces: Vec<(usize, bool)> = Vec::new();
    for (start, word) in text.split_word_bound_indices() {
        let mut before = None;
        for (offset, c) in word.char_indices() {
            let separator = SEPARATORS.contains(c);
            let run = separator && pieces.last().is_some_and(|piece| piece.1);
            if before != Some(separator)
                && !run
                && let Ok(index) = starts.binary_search(&(start + offset))
            {
                pieces.push((from + index, separator));
            }
            before = Some(separator);
        }
    }
    pieces
}

fn piece_left(line: &Line) -> usize {
    let mut end = line.caret;
    while end > 0 && blank_at(line, end - 1) {
        end -= 1;
    }
    let mut start = end;
    while start > 0 && !blank_at(line, start - 1) {
        start -= 1;
    }
    pieces(line, start, end).last().map_or(0, |piece| piece.0)
}

fn piece_right(line: &Line) -> usize {
    let mut start = line.caret;
    while blank_at(line, start) {
        start += 1;
    }
    let mut end = start;
    while end < line.glyphs.len() && !blank_at(line, end) {
        end += 1;
    }
    pieces(line, start, end).get(1).map_or(end, |piece| piece.0)
}

/// Ctrl+D in a box that holds text deletes a letter; it leaves an empty one.
pub(crate) fn deletes(key: &Key, line: &Line) -> Option<Key> {
    let ctrl_d = matches!(key, Key::Chord('d', mods) if *mods == Mods { ctrl: true, ..Mods::NONE });
    (ctrl_d && !line.glyphs.is_empty()).then_some(Key::Named(Named::Delete, Mods::NONE))
}

/// A newline key as the text it types, for boxes that take it as one.
pub(crate) fn newline(key: &Key, manner: Manner) -> Option<Key> {
    let types = match key {
        Key::Named(Named::Enter, mods) if manner.old => mods.shift && !mods.alt && !mods.ctrl,
        Key::Chord('j', _) if manner.old => false,
        Key::Named(Named::Enter, mods) => (mods.shift || mods.alt) && !mods.ctrl && !mods.other,
        Key::Chord('j', mods) => mods.ctrl && !mods.shift && !mods.alt && !mods.other,
        _ => false,
    };
    types.then(|| Key::Text(NEWLINE.to_owned()))
}

#[cfg(test)]
#[path = "boxkeys_tests.rs"]
mod tests;
