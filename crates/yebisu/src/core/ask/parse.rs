//! The question on a waiting terminal's screen, as text: what is asked and
//! which keys answer it.
//!
//! Terminal text can imitate a menu: a list in the agent's own words, an old
//! menu, a description that holds numbers. A key is offered only for the
//! shapes real prompts have, at the bottom of the screen, and only when
//! nothing about it is ambiguous. Everything else has no choices, and the
//! card opens the agent instead.
use std::ops::Range;

/// Lines of the screen kept above the choices.
const LINES: usize = 40;
/// The keys 1 to 9: with more options a digit may wait for a second one.
const CHOICES: usize = 9;
/// Rows a program may draw below its menu: key hints and a status line.
const TAIL: usize = 3;
/// Lines taken as the question when nothing marks where it begins.
const UNMARKED: usize = 8;
/// The most lines a card shows, whatever a terminal holds.
const SHOWN: usize = 12;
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
    /// The lines above the choices, without blank ones and frames.
    pub(crate) lines: Vec<String>,
    /// Where in `lines` the question begins, when the screen marks it.
    pub(crate) start: Option<usize>,
    /// The lines right under a dashed line or the edge of an inner box, with
    /// which programs set apart what they ask about.
    pub(crate) parts: Vec<usize>,
    pub(crate) choices: Vec<Choice>,
    /// The program says that lines above these did not fit its terminal.
    pub(crate) hidden: bool,
}

/// What a card of some height shows of a question.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Shown {
    pub(crate) lines: Vec<String>,
    /// Lines of the question that did not fit; 0 when all is shown.
    pub(crate) left: usize,
    /// Nothing marks where the question begins, and there is more above.
    pub(crate) above: bool,
}

impl Shown {
    /// Whether a line of the question may be missing.
    pub(crate) fn is_cut(&self) -> bool {
        self.left > 0 || (self.above && self.lines.len() < UNMARKED / 2)
    }
}

/// Text without white space: the same words at any terminal width.
pub(super) fn squashed<'a>(parts: impl IntoIterator<Item = &'a str>) -> String {
    parts
        .into_iter()
        .flat_map(str::chars)
        .filter(|c| !c.is_whitespace())
        .collect()
}

/// The marks that begin a question in the terminals of known agents.
fn bullet(c: char) -> bool {
    matches!(c, '●' | '⏺' | '•' | '✻' | '✳' | '◆' | '■' | '⚠')
}

/// A line without the mark that begins it.
fn plain(line: &str) -> &str {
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
fn repeats(line: &str, above: &[&str]) -> bool {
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
    pub(super) fn question(&self) -> Range<usize> {
        let last = self.lines.len();
        self.start.unwrap_or(last.saturating_sub(UNMARKED))..last
    }

    /// Whether `now` asks the same thing, wrapped at any width. The text
    /// above a marked question may have moved on.
    pub(crate) fn same(&self, now: &Self) -> bool {
        let words = |ask: &Self| squashed(ask.lines[ask.question()].iter().map(String::as_str));
        let keys = |ask: &Self| -> Vec<_> {
            let of = |c: &Choice| (c.key.clone(), c.press, squashed([&*c.label, &*c.detail]));
            ask.choices.iter().map(of).collect()
        };
        keys(self) == keys(now) && words(self) == words(now)
    }

    /// The part of the question a card of `room` lines shows; 0 is all of it.
    /// What does not fit is counted, never dropped in silence; only a
    /// "Do you want to proceed?" goes without a word, and where room is short
    /// a title such as "Bash command".
    pub(crate) fn shown(&self, room: usize) -> Shown {
        let all = &self.lines[self.question()];
        let room = if room == 0 { SHOWN } else { room.min(SHOWN) };
        let mut told: Vec<&str> = all.iter().map(|line| plain(line)).collect();
        if told.iter().any(|line| !says_nothing(line)) {
            told.retain(|line| !says_nothing(line));
        }
        if let Some((last, above)) = told.split_last()
            && repeats(last, above)
        {
            told.pop();
        }
        if told.len() > room && names_a_tool(told[0]) {
            told.remove(0);
        }
        let left = told.len().saturating_sub(room);
        // A marked question begins with its subject; without a mark the last
        // lines are the nearest to what is asked.
        let marked = self.start.is_some();
        let skip = if marked { 0 } else { left };
        Shown {
            lines: told[skip..]
                .iter()
                .take(room)
                .map(|line| (*line).to_owned())
                .collect(),
            left: if marked { left } else { 0 },
            above: !marked && (left > 0 || self.lines.len() > all.len()),
        }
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
    /// A solid line across the screen, or the end of a frame.
    Rule,
    /// The top of a frame.
    Top,
    /// A dashed line, or an edge of a frame inside another one.
    Part,
}

fn frame(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\u{2500}'..='\u{257f}' | '▌' | '▐' | '▔' | '▁')
}

fn edge(raw: &str) -> Edge {
    let raw = raw.trim();
    let solid = raw.contains(['─', '━', '═', '╭', '┌', '▔', '▁']);
    if raw.starts_with(['│', '┃', '║']) && solid || raw.contains(['╌', '╍', '┄', '┅', '┈', '┉'])
    {
        Edge::Part
    } else if raw.starts_with(['╭', '┌', '┏', '╔']) {
        Edge::Top
    } else if solid {
        Edge::Rule
    } else {
        Edge::None
    }
}

impl Row {
    fn new(raw: &str) -> Self {
        let ended = raw.trim_end_matches(frame);
        let text = ended.trim_start_matches(frame);
        // Long gaps push the end of a command out of sight.
        let mut words = String::with_capacity(text.len());
        let mut gap = 0;
        for c in text.chars() {
            gap = if c.is_whitespace() { gap + 1 } else { 0 };
            if gap <= 2 {
                words.push(c);
            }
        }
        let columns = |text: &str| text.chars().map(cells).sum::<usize>();
        Self {
            indent: columns(ended) - columns(text),
            width: columns(ended),
            edge: match text {
                "" => edge(raw),
                _ => Edge::None,
            },
            text: words,
        }
    }
}

/// Columns of a character: East Asian wide and emoji take two.
fn cells(c: char) -> usize {
    let wide = matches!(c, '\u{1100}'..='\u{115f}' | '\u{2e80}'..='\u{a4cf}'
        | '\u{ac00}'..='\u{d7a3}' | '\u{f900}'..='\u{faff}' | '\u{fe30}'..='\u{fe6f}'
        | '\u{ff00}'..='\u{ff60}' | '\u{ffe0}'..='\u{ffe6}' | '\u{1f300}'..='\u{1faff}'
        | '\u{20000}'..='\u{3fffd}');
    1 + usize::from(wide)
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
fn menu(rows: &[Row], columns: usize, letters: bool) -> Option<(usize, Vec<Choice>)> {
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
            let needed = rows[last].width + 1 + word.chars().map(cells).sum::<usize>();
            let wrapped = choice.detail.is_empty() && needed + FRAME_SLACK > columns;
            let to = if wrapped {
                &mut choice.label
            } else {
                &mut choice.detail
            };
            if !to.is_empty() {
                to.push(' ');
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
    parts: Vec<usize>,
    /// The top of the frame that is still open at the choices.
    open: Option<usize>,
}

/// The first line of the question at the end of `lines`: in the frame around
/// it, under the solid rule that begins a program's own dialog, after a
/// bullet, or the words that open a prompt.
fn start(lines: &[String], edges: &Edges) -> Option<usize> {
    let first = lines.len().saturating_sub(LINES);
    let recent = |at: &usize| (first..lines.len()).contains(at);
    // What stands inside may have bullets and rules of its own.
    if let Some(top) = edges.open.filter(recent) {
        return Some(top);
    }
    let dialog = edges.parts.last().and_then(|part| {
        let above = edges.rules.iter().rev().find(|rule| *rule <= part)?;
        let title = lines.get(*above)?;
        let known = names_a_tool(title) || title == "Ready to code?";
        known.then_some(*above).filter(recent)
    });
    dialog.or_else(|| {
        (first..lines.len()).rev().find(|index| {
            let more = lines.len() - index > 1;
            lines[*index].starts_with(bullet)
                || (more && (edges.rules.contains(index) || opens(&lines[*index])))
        })
    })
}

/// Reads a screen `columns` wide, given as its logical rows.
pub(crate) fn parse(screen: &[String], columns: usize) -> Ask {
    let rows: Vec<Row> = screen.iter().map(|row| Row::new(row)).collect();
    let numbered = menu(&rows, columns, false).or_else(|| menu(&rows, columns, true));
    let (end, choices) = numbered.unwrap_or_else(|| {
        let mut filled = rows.iter().rev().filter(|row| !row.text.is_empty());
        let mut last = filled.next();
        // A text prompt that is still empty stands under its question.
        if last.is_some_and(|row| row.text.chars().all(prompt)) {
            last = filled.next();
        }
        let line = last.and_then(|row| yes_no(&row.text));
        (
            rows.len(),
            line.or_else(|| press_enter(&rows)).unwrap_or_default(),
        )
    });
    let mut lines = Vec::new();
    let mut edges = Edges::default();
    for (row, raw) in rows[..end].iter().zip(screen) {
        match row.edge {
            Edge::Part => edges.parts.push(lines.len()),
            Edge::Top => {
                edges.rules.push(lines.len());
                edges.open = Some(lines.len());
            }
            Edge::Rule => {
                edges.rules.push(lines.len());
                edges.open = edges
                    .open
                    .filter(|_| !raw.trim().starts_with(['╰', '└', '┗', '╚']));
            }
            Edge::None if row.text.chars().all(prompt) => {}
            Edge::None => lines.push(row.text.clone()),
        }
    }
    let skip = lines.len().saturating_sub(LINES);
    Ask {
        start: start(&lines, &edges).map(|index| index - skip),
        parts: edges
            .parts
            .iter()
            .filter_map(|at| at.checked_sub(skip))
            .collect(),
        lines: lines.split_off(skip),
        choices,
        hidden: rows[end..].iter().any(hides),
    }
}
