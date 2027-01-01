//! The question on a waiting terminal's screen, as text: what is asked and
//! which keys answer it.
//!
//! Terminal text can imitate a menu: a list in the agent's own words, an old
//! menu, a description that holds numbers. A key is offered only for the
//! shapes real prompts have, at the bottom of the screen, and only when
//! nothing about it is ambiguous. Everything else has no choices, and the
//! card opens the agent instead.
use super::{
    dialog::{Dialog, Layout, Lines, find},
    rows::{self, Written, columns, mend, squashed},
};
use std::{ops::Range, sync::Arc};

/// Lines of the screen kept above the choices: more than any terminal has.
const LINES: usize = 200;
/// The keys 1 to 9: with more options a digit may wait for a second one.
const CHOICES: usize = 9;
/// Rows a program may draw below its menu: key hints and a status line.
const TAIL: usize = 3;
/// Lines taken as the question when nothing marks where it begins.
const UNMARKED: usize = 8;
/// The most lines a card shows before all of them are asked for.
const SHOWN: usize = 12;
/// Rows with words from the bottom in which a program has its input line.
const INPUT: usize = 5;
/// What a wrapped row may leave free at its right end inside a frame.
const FRAME_SLACK: usize = 6;

/// How a choice is typed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Press {
    /// The key alone answers: a menu.
    Key,
    /// A line prompt: the key, then Return once the prompt shows the key.
    Line,
    Return,
    Escape,
}

/// One answer the terminal offers: the key to press and its words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Choice {
    /// What is typed; `enter` and `esc` name those keys.
    pub(crate) key: String,
    pub(crate) label: String,
    /// The lines a menu puts under an option.
    pub(crate) detail: String,
    pub(crate) press: Press,
}

impl Choice {
    fn new(key: &str, label: &str, press: Press) -> Self {
        Self {
            key: key.to_owned(),
            label: label.to_owned(),
            detail: String::new(),
            press,
        }
    }

    /// Whether the answer outlives this question ("don't ask again").
    pub(crate) fn lasts(&self) -> bool {
        let words = format!("{} {}", self.label, self.detail).to_lowercase();
        const LASTING: [&str; 9] = [
            "again", "always", "auto", "every", "remember", "session", "trust", "今後", "常に",
        ];
        LASTING.iter().any(|word| words.contains(word))
    }
}

/// A question as its terminal shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Ask {
    /// The lines above the choices, without blank ones and frames, and without
    /// the spaces around them: what they are known by.
    pub(crate) lines: Vec<String>,
    /// The spaces before each of them.
    pub(super) indents: Vec<usize>,
    /// Where in `lines` the question seems to begin.
    pub(crate) start: Option<usize>,
    /// Nothing above `start` can belong to the question.
    pub(crate) sure: bool,
    pub(super) layout: Option<Layout>,
    /// The lines right under an edge around what the question is about.
    pub(super) parts: Vec<usize>,
    /// For every empty row of a dialog, the line under it.
    pub(super) gaps: Vec<usize>,
    pub(crate) choices: Vec<Choice>,
    /// The program says that some lines did not fit its terminal.
    pub(crate) hidden: bool,
    /// The program closed its empty rows, and may have left out others.
    pub(super) closed: bool,
    /// There may be lines above the first one kept here.
    pub(super) more: bool,
    /// The first line that is the program's input line or stands below it,
    /// when it waits for words.
    pub(super) input: Option<usize>,
    /// What its command may do that cannot be taken back.
    pub(crate) risk: Option<super::Risk>,
    /// What it has in common with the same question of another agent, if an
    /// answer may be for both.
    pub(crate) together: Option<Arc<super::Together>>,
    /// Where its program runs, as its host tells.
    pub(crate) folder: Option<String>,
    /// The width of its terminal.
    pub(crate) columns: usize,
}

/// What a card of some height shows of a question.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Shown {
    pub(crate) lines: Vec<String>,
    /// Lines of the question that did not fit; 0 when all is shown.
    pub(crate) left: usize,
    /// Nothing tells where the question begins, and there is more above.
    pub(crate) above: bool,
}

impl Shown {
    /// Whether a line of the question may be missing.
    pub(crate) fn is_cut(&self) -> bool {
        self.left > 0 || self.above
    }
}

/// The marks that begin a message in the terminals of known agents.
fn bullet(c: char) -> bool {
    matches!(c, '●' | '⏺' | '•' | '◦' | '✻' | '✳' | '◆' | '■' | '⚠')
}

/// A line without the mark that begins it.
pub(super) fn plain(line: &str) -> &str {
    let words = line.trim_start_matches(bullet).trim_start();
    if words.is_empty() { line } else { words }
}

/// A question every permission prompt ends with; it says nothing a card
/// with answer buttons does not say.
fn says_nothing(line: &str) -> bool {
    const PLAIN: [&str; 10] = [
        "allow command",
        "allow this command",
        "continue",
        "do you want to allow this",
        "do you want to continue",
        "do you want to proceed",
        "proceed",
        "run this command",
        "would you like to proceed",
        "would you like to run the following command",
    ];
    let line = line.to_lowercase();
    PLAIN.contains(&line.trim_end_matches(['?', ':', ' ']))
}

/// "Do you want to make this edit to layout.rs?" under the file's own path.
fn repeats(line: &str, above: &[String]) -> bool {
    let line = line.to_lowercase();
    let file = line
        .strip_prefix("do you want to make this edit to ")
        .or_else(|| line.strip_prefix("do you want to create "));
    let file = file.map(|file| file.trim_end_matches('?'));
    file.is_some_and(|file| above.iter().any(|line| line.to_lowercase().ends_with(file)))
}

/// The title some prompts begin with. What it is about stands below it.
pub(crate) fn names_a_tool(line: &str) -> bool {
    const TOOLS: [&str; 10] = [
        "bash command",
        "create file",
        "edit file",
        "fetch",
        "read file",
        "run command",
        "tool use",
        "update file",
        "web search",
        "write file",
    ];
    let line = line.trim().to_lowercase();
    TOOLS.contains(&line.as_str()) || line.starts_with("ask · ")
}

impl Ask {
    /// The lines that can belong to the question: all, when nothing tells
    /// for certain where it begins.
    pub(crate) fn question(&self) -> &[String] {
        &self.lines[self.range()]
    }

    /// The lines from where the question seems to begin: with the terminal in
    /// front of them, nobody needs the ones above.
    pub(crate) fn nearest(&self) -> &[String] {
        let last = self.lines.len();
        &self.lines[self.start.unwrap_or(last.saturating_sub(UNMARKED))..]
    }

    pub(super) fn range(&self) -> Range<usize> {
        self.start.filter(|_| self.sure).unwrap_or(0)..self.lines.len()
    }

    /// The lines that say what it asks about: between two edges, or from the
    /// prompt of a command on.
    pub(super) fn about(&self) -> Range<usize> {
        let command = |at: &&usize| self.lines[**at].starts_with("$ ");
        match (self.layout, &self.parts[..]) {
            (Some(Layout::Titled), _) => {
                let first = self.gaps.iter().find(command);
                first.map_or(0..0, |first| *first..self.lines.len())
            }
            (Some(_), [from, to]) => *from..*to,
            _ => 0..0,
        }
    }

    /// Some of its lines as the terminal has them, with the spaces before them
    /// and the empty rows among those it asks about.
    pub(super) fn rows(&self, range: Range<usize>) -> Vec<String> {
        // Of an unknown program the margin is what all of its lines have, but
        // for the one with the mark of a message.
        let margin = match self.layout {
            Some(_) => 0,
            None => range
                .clone()
                .filter(|at| !self.lines[*at].starts_with(bullet))
                .filter_map(|at| self.indents.get(at).copied())
                .min()
                .unwrap_or_default(),
        };
        let indents = self
            .indents
            .iter()
            .map(|indent| indent.saturating_sub(margin));
        let indents: Vec<usize> = indents.collect();
        rows::write(&self.lines, &indents, (range, &self.about(), &self.gaps))
    }

    pub(super) fn written(&self, from: usize) -> Written {
        Written {
            rows: self.rows(from..self.lines.len()),
            width: self.columns,
            exact: self.layout.is_some(),
        }
    }

    /// The rows from where the question seems to begin.
    pub(crate) fn nearest_rows(&self) -> Written {
        self.written(self.lines.len() - self.nearest().len())
    }

    /// Whether `now` asks the same thing, wrapped at any width. The text
    /// above a question may have moved on when it is certain where it begins.
    pub(crate) fn same(&self, now: &Self) -> bool {
        let words = |ask: &Self| -> Vec<_> {
            let of = |c: &Choice| (c.key.clone(), c.press, squashed([&*c.label, &*c.detail]));
            ask.choices.iter().map(of).collect()
        };
        let choices = match self.columns == now.columns {
            true => self.choices == now.choices,
            false => words(self) == words(now),
        };
        choices
            && self
                .written(self.range().start)
                .same(&now.written(now.range().start))
    }

    /// The part of the question a card of `room` lines shows; 0 is as much as
    /// a card shows at first. What does not fit is counted, never dropped in
    /// silence; only a "Do you want to proceed?" goes without a word, and
    /// where room is short a title such as "Bash command".
    pub(crate) fn shown(&self, room: usize) -> Shown {
        let from = self.lines.len() - self.nearest().len();
        let room = if room == 0 { SHOWN } else { room.min(SHOWN) };
        let mut told = self.told(from);
        if told.len() > room && self.start.is_some() && names_a_tool(&told[0]) {
            told.remove(0);
        }
        let left = told.len().saturating_sub(room);
        // A marked question begins with its subject; without a mark the last
        // lines are the nearest to what is asked.
        let marked = self.start.is_some();
        let above = !self.sure && (from > 0 || self.more || (left > 0 && !marked));
        let lines = told.into_iter().skip(if marked { 0 } else { left });
        Shown {
            lines: lines.take(room).collect(),
            left: if marked { left } else { 0 },
            above,
        }
    }

    /// Every line that can belong to the question, for a card that was asked
    /// for all of it.
    pub(crate) fn all(&self) -> Shown {
        Shown {
            lines: self.told(self.range().start),
            left: 0,
            above: !self.sure && self.more,
        }
    }

    /// Whether the terminal itself may not show all of the question: nobody
    /// can read it whole from here.
    pub(crate) fn is_partial(&self) -> bool {
        self.hidden || self.all().above
    }

    /// Whether it asks for a tap and its terminal is too low for it.
    pub(crate) fn outgrows(&self) -> bool {
        self.hidden || !self.choices.is_empty() && self.is_partial()
    }

    /// The rows from line `from` on, without the program's own words around
    /// them that say no more than the answer buttons.
    fn told(&self, from: usize) -> Vec<String> {
        let mut range = from..self.lines.len();
        // Codex asks first, the others last. Between there is what they ask
        // about, and there a "continue" is a part of a command.
        let asks = |line: &String| line.ends_with(['?', ':']) && says_nothing(line);
        let first = matches!(self.layout, None | Some(Layout::Titled));
        let last = self.layout != Some(Layout::Titled);
        if last
            && let Some((last, above)) = self.lines[range.clone()].split_last()
            && !above.is_empty()
            && (repeats(last, above) || asks(last))
        {
            range.end -= 1;
        }
        if first && range.len() > 1 && asks(&self.lines[range.start]) {
            range.start += 1;
        }
        let begins = range.start;
        let mut told = self.rows(range);
        if self.layout.is_none()
            && let Some(first) = told.first_mut()
        {
            *first = plain(&self.lines[begins]).to_owned();
        }
        told.iter().map(|row| rows::close(row)).collect()
    }
}

/// A row without the frame around it.
struct Row {
    indent: usize,
    text: String,
    /// Columns up to the end of its text.
    width: usize,
    edge: Edge,
}

/// A row without words.
#[derive(Clone, Copy, PartialEq)]
enum Edge {
    None,
    /// A line across the screen, or the end of a frame.
    Rule,
    /// The top of a frame.
    Top,
}

fn frame(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\u{2500}'..='\u{257f}' | '▌' | '▐' | '▔' | '▁')
}

fn edge(raw: &str) -> Edge {
    let raw = raw.trim();
    if raw.starts_with(['╭', '┌', '┏', '╔']) {
        Edge::Top
    } else if raw.contains(['─', '━', '═', '╭', '┌', '▔', '▁']) {
        Edge::Rule
    } else {
        Edge::None
    }
}

impl Row {
    fn new(raw: &str) -> Self {
        let ended = raw.trim_end_matches(frame);
        let text = ended.trim_start_matches(frame);
        Self {
            indent: columns(ended) - columns(text),
            width: columns(ended),
            edge: match text {
                "" => edge(raw),
                _ => Edge::None,
            },
            text: text.to_owned(),
        }
    }
}

/// The mark of a text prompt, and of the selected option in most menus.
fn prompt(c: char) -> bool {
    matches!(c, '❯' | '›' | '>' | '▶' | '▸' | '→')
}

/// The mark in front of the selected option of a menu.
fn pointer(c: char) -> bool {
    prompt(c) || matches!(c, '●' | '◉')
}

/// The options of a menu name their key: a number before the words, or a
/// letter in brackets after them.
struct Entry {
    column: usize,
    pointed: bool,
    /// 0 for a letter.
    number: usize,
    key: String,
    label: String,
}

fn entry(row: &Row, letters: bool) -> Option<Entry> {
    let pointed = row.text.starts_with(pointer);
    let words = row.text.trim_start_matches(pointer).trim_start();
    let skipped = row.text.chars().count() - words.chars().count();
    let (number, key, label) = if letters {
        let (label, key) = words.strip_suffix(')')?.rsplit_once('(')?;
        let single = key.len() == 1 && key.bytes().all(|b| b.is_ascii_alphanumeric());
        (single || key == "esc").then_some((0, key, label))?
    } else {
        let digits = words.bytes().take_while(u8::is_ascii_digit).count();
        let (key, label) = words.split_at_checked(digits)?;
        let label = label.strip_prefix(['.', ')'])?;
        let spaced = label.is_empty() || label.starts_with(char::is_whitespace);
        (spaced && digits <= 3).then_some((key.parse().ok()?, key, label))?
    };
    let label = label.trim();
    (!label.is_empty()).then(|| Entry {
        column: row.indent + skipped,
        pointed,
        number,
        key: key.to_owned(),
        label: label.to_owned(),
    })
}

/// `↓ 4. More`: options the menu does not show now.
fn scrolled(row: &Row) -> bool {
    let words = row.text.strip_prefix(['↑', '↓', '⌄', '⌃']);
    words.is_some_and(|words| words.trim_start().starts_with(|c: char| c.is_ascii_digit()))
        && !hides(row)
}

/// `↑ 3 more lines`: what stands above the menu is not all of the question.
fn hides(row: &Row) -> bool {
    let words = row.text.strip_prefix('↑').unwrap_or_default().trim();
    let count = words.strip_suffix(" more lines");
    let count = count.or_else(|| words.strip_suffix(" more line"));
    count.is_some_and(|count| !count.is_empty() && count.bytes().all(|b| b.is_ascii_digit()))
}

/// The one menu of the screen: options in one column around the only
/// pointer, nothing but a few hints below. Returns its first row too.
fn menu(rows: &[Row], width: usize, letters: bool) -> Option<(usize, Vec<Choice>)> {
    let entries: Vec<Option<Entry>> = rows.iter().map(|row| entry(row, letters)).collect();
    let mut pointed = (0..rows.len()).filter(|i| entries[*i].as_ref().is_some_and(|e| e.pointed));
    let (at, None) = (pointed.next()?, pointed.next()) else {
        return None; // a second pointer: one of them is an imitation
    };
    let anchor = entries[at].as_ref()?;
    let of_menu = |i: usize| entries[i].as_ref().filter(|e| e.column == anchor.column);
    // Up to the first option: only options, and lines that belong to them.
    let mut first = at;
    for index in (0..at).rev() {
        if !letters && of_menu(first)?.number == 1 {
            break;
        }
        let row = &rows[index];
        match of_menu(index) {
            Some(_) => first = index,
            None if row.text.is_empty() && !letters => {}
            None if row.indent > anchor.column => {}
            None => break,
        }
    }
    if rows.iter().any(scrolled) {
        return None;
    }
    let end = (at..rows.len()).rev().find(|i| of_menu(*i).is_some())?;
    let mut choices: Vec<Choice> = Vec::new();
    let mut tail = 0;
    let mut last = first;
    for index in first..rows.len() {
        let row = &rows[index];
        if row.text.is_empty() {
            continue;
        }
        let apart = index > end && index > last + 1;
        let found = of_menu(index);
        if let (Some(found), 0) = (found, tail) {
            if !letters && found.number != choices.len() + 1 {
                return None; // a gap, or a second list
            }
            let press = if found.key == "esc" {
                Press::Escape
            } else {
                Press::Key
            };
            choices.push(Choice::new(&found.key, &found.label, press));
        } else if tail == 0 && !apart && row.indent > anchor.column {
            let choice = choices.last_mut()?;
            // A word that did not fit went to the next row: one label.
            let word = row.text.split(' ').next().unwrap_or_default();
            let needed = rows[last].width + 1 + columns(word);
            let wrapped = choice.detail.is_empty() && needed + FRAME_SLACK > width;
            let to = if wrapped {
                &mut choice.label
            } else {
                &mut choice.detail
            };
            if !to.is_empty() {
                to.push_str(mend(&rows[last].text, &row.text, width));
            }
            to.push_str(&row.text);
        } else {
            // Below the menu: hints. A list or a text prompt there means that
            // the menu is not what the program reads now.
            tail += 1;
            if tail > TAIL || entries[index].is_some() || row.text.starts_with(prompt) {
                return None;
            }
        }
        last = index;
    }
    let mut keys: Vec<&str> = choices.iter().map(|c| c.key.as_str()).collect();
    keys.sort_unstable();
    keys.dedup();
    let clear = keys.len() == choices.len() && (2..=CHOICES).contains(&choices.len());
    clear.then_some((first, choices))
}

/// `Overwrite? [y/N]`: a line prompt that names both answers and holds no
/// text yet.
fn yes_no(text: &str) -> Option<Vec<Choice>> {
    let text = text.trim_end_matches(|c| matches!(c, ' ' | ':' | '?') || prompt(c));
    let inner = match text.strip_suffix([']', ')']) {
        Some(open) => &open[open.rfind(['[', '('])? + 1..],
        None => text.rsplit(' ').next()?,
    };
    let (yes, no) = match inner.to_ascii_lowercase().as_str() {
        "y/n" => ("y", "n"),
        "yes/no" => ("yes", "no"),
        _ => return None,
    };
    Some(vec![
        Choice::new(yes, "Yes", Press::Line),
        Choice::new(no, "No", Press::Line),
    ])
}

/// The words after `key` in a hint: `press enter to continue or esc ...`.
fn hint(text: &str, keys: &[&str]) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let end = keys
        .iter()
        .find_map(|key| Some(lower.find(key)? + key.len()))?;
    let rest = lower.get(end..)?;
    let rest = rest.strip_prefix(" to ").unwrap_or_default();
    let cut = [" or ", ",", ".", " · ", ")", ";", "…"];
    let stop = cut.iter().filter_map(|mark| rest.find(mark)).min();
    Some(rest[..stop.unwrap_or(rest.len())].trim().to_owned())
}

/// `Press Enter to continue`, unless Return would choose from a list.
fn press_enter(rows: &[Row]) -> Option<Vec<Choice>> {
    let mut last = rows.iter().rev().filter(|row| !row.text.is_empty());
    let text = &last.next()?.text;
    let enter = [
        "press enter",
        "press return",
        "press any key",
        "hit enter",
        "hit return",
    ];
    let does = hint(text, &enter)?;
    // Return would take what a list has selected, by colour alone perhaps.
    let picks = [
        "accept", "apply", "approve", "choose", "confirm", "pick", "select", "submit",
    ];
    if picks.iter().any(|verb| does.starts_with(verb))
        || last.take(SHOWN).any(|row| row.text.starts_with(prompt))
    {
        return None;
    }
    let named = |key: &str, does: String| {
        if does.is_empty() {
            format!("Press {key}")
        } else {
            format!("{key}: {does}")
        }
    };
    let mut choices = vec![Choice::new("enter", &named("Enter", does), Press::Return)];
    let escape = hint(text, &["esc", "escape"]).filter(|does| !does.is_empty());
    if let Some(does) = escape {
        choices.push(Choice::new("esc", &named("Esc", does), Press::Escape));
    }
    Some(choices)
}

/// Words that open a prompt whose command stands below them.
fn opens(line: &str) -> bool {
    let line = line.to_lowercase();
    [
        "allow ",
        "approve ",
        "do you want to ",
        "would you like to ",
    ]
    .iter()
    .any(|words| line.starts_with(words))
}

/// Where the rows above the choices are set apart, as places in the lines:
/// each is the line right under it.
#[derive(Default)]
struct Edges {
    rules: Vec<usize>,
    /// The top of the frame that is still open at the choices.
    open: Option<usize>,
}

/// Where the question at the end of `lines` seems to begin, on a screen that
/// ends in no known dialog: in the frame around it, under the last rule,
/// after a bullet, or with the words that open a prompt.
fn start(lines: &[String], edges: &Edges) -> Option<usize> {
    edges.open.filter(|top| *top < lines.len()).or_else(|| {
        (0..lines.len()).rev().find(|index| {
            let more = lines.len() - index > 1;
            lines[*index].starts_with(bullet)
                || (more && (edges.rules.contains(index) || opens(&lines[*index])))
        })
    })
}

/// Whether the message that begins in row `at` is the last one of an agent's
/// transcript. There a mark at the left edge begins each message, and all of
/// it stands behind a margin; a command printed at the left edge could hold
/// such a mark itself.
fn is_last_message(screen: &[String], at: usize) -> bool {
    let edge = |row: &String| row.chars().next().filter(|c| !c.is_whitespace());
    let mark = |c: char| !c.is_alphanumeric();
    at < screen.len()
        && screen[at].starts_with(bullet)
        && screen[at + 1..].iter().all(|row| edge(row).is_none())
        && screen[..at].iter().filter_map(edge).all(mark)
}

/// The row in which a program without a menu waits for words: the last one
/// with the mark of a prompt, when no message stands below it.
fn input_line(rows: &[Row]) -> Option<usize> {
    let filled = (0..rows.len())
        .rev()
        .filter(|row| !rows[*row].text.is_empty());
    let mut near = filled
        .take(INPUT)
        .take_while(|row| !rows[*row].text.starts_with(bullet));
    near.find(|row| rows[*row].text.starts_with(prompt))
}

/// The question above row `end` of a screen, without its choices.
fn above(rows: &[Row], screen: &[String], end: usize, menu: bool) -> Ask {
    let mut ask = Ask::default();
    let mut edges = Edges::default();
    // The row each line stands in.
    let mut at = Vec::new();
    let dialog = menu.then(|| find(&screen[..end])).flatten();
    let top = dialog.as_ref().map_or(end, |dialog| dialog.top);
    let input = input_line(rows).filter(|_| !menu);
    let below_input = |row: usize| input.is_some_and(|input| row >= input);
    for (index, (row, raw)) in rows[..top].iter().zip(screen).enumerate() {
        match row.edge {
            // The lines around an input line.
            Edge::Top | Edge::Rule if input.is_some_and(|input| index + 1 >= input) => {}
            Edge::Top => {
                edges.rules.push(ask.lines.len());
                edges.open = Some(ask.lines.len());
            }
            Edge::Rule => {
                edges.rules.push(ask.lines.len());
                edges.open = edges
                    .open
                    .filter(|_| !raw.trim().starts_with(['╰', '└', '┗', '╚']));
            }
            // An empty input line has no words, and in a command it is a row.
            Edge::None if row.text.chars().all(prompt) && (row.text.is_empty() || !menu) => {}
            Edge::None => {
                if below_input(index) && ask.input.is_none() {
                    ask.input = Some(ask.lines.len());
                }
                ask.lines.push(row.text.clone());
                ask.indents.push(row.indent);
                at.push(index);
            }
        }
    }
    let before = ask.lines.len();
    if let Some(Dialog {
        layout,
        lines,
        hidden,
        ..
    }) = dialog
    {
        let Lines {
            words,
            indents,
            gaps,
            parts,
            closed,
        } = lines;
        let below = |at: usize| at + before;
        ask.lines.extend(words);
        ask.indents.extend(indents);
        ask.gaps = gaps.into_iter().map(below).collect();
        ask.parts = parts.into_iter().map(below).collect();
        (ask.start, ask.sure) = (Some(before), true);
        (ask.layout, ask.hidden, ask.closed) = (Some(layout), hidden, closed);
    } else {
        // Nothing at or below the input line begins a question.
        let last = ask.input.unwrap_or(ask.lines.len());
        ask.start = start(&ask.lines[..last], &edges);
        let begins = ask.start.and_then(|start| at.get(start));
        // The line above an input line is a part of it.
        let bottom = input.map_or(end, |input| {
            let lines = (0..input)
                .rev()
                .take_while(|row| rows[*row].edge != Edge::None);
            input - lines.count()
        });
        ask.sure = begins.is_some_and(|at| is_last_message(&screen[..bottom], *at));
        // It may have begun before the screen moved on.
        ask.more = !ask.sure && rows.first().is_some_and(|row| !row.text.is_empty());
    }
    ask.keep_last(LINES);
    ask
}

impl Ask {
    /// Forgets all but the last `most` lines.
    fn keep_last(&mut self, most: usize) {
        let Some(gone) = self.lines.len().checked_sub(most).filter(|gone| *gone > 0) else {
            return;
        };
        self.lines.drain(..gone);
        self.indents.drain(..gone);
        self.start = self.start.and_then(|start| start.checked_sub(gone));
        self.sure &= self.start.is_some();
        self.more = true;
        self.input = self.input.map(|input| input.saturating_sub(gone));
        for places in [&mut self.parts, &mut self.gaps] {
            *places = places
                .iter()
                .filter_map(|at| at.checked_sub(gone))
                .collect();
        }
    }
}

/// Reads a screen `columns` wide, given as its logical rows.
pub(crate) fn parse(screen: &[String], columns: usize) -> Ask {
    let rows: Vec<Row> = screen.iter().map(|row| Row::new(row)).collect();
    let numbered = menu(&rows, columns, false).or_else(|| menu(&rows, columns, true));
    let Some((end, choices)) = numbered else {
        let mut filled = rows.iter().rev().filter(|row| !row.text.is_empty());
        let mut last = filled.next();
        // A text prompt that is still empty stands under its question.
        if last.is_some_and(|row| row.text.chars().all(prompt)) {
            last = filled.next();
        }
        let line = last.and_then(|row| yes_no(&row.text));
        let choices = line.or_else(|| press_enter(&rows)).unwrap_or_default();
        let mut ask = above(&rows, screen, rows.len(), false);
        (ask.choices, ask.columns) = (choices, columns);
        ask.risk = ask.find_risk();
        ask.together = ask.find_together().map(Arc::new);
        return ask;
    };
    let mut ask = above(&rows, screen, end, true);
    (ask.choices, ask.columns) = (choices, columns);
    ask.hidden |= rows[end..].iter().any(hides);
    ask.risk = ask.find_risk();
    ask.together = ask.find_together().map(Arc::new);
    ask
}
