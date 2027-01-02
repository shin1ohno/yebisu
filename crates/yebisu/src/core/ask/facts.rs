//! What decides a permission question, for the prompts of Claude Code, Codex
//! and Gemini CLI: what the agent wants to do, to what, and where.
//!
//! The layouts are those the programs draw in December 2026: Claude Code
//! 2.1.358 as it runs, Codex and Gemini CLI from their sources and snapshots.
//! A prompt is only read when all of its fixed words stand where that program
//! puts them; anything else is no `Facts` and is shown whole. Fixed words are
//! left out on an exact match alone, and every other line of the question is
//! in one of the parts, so that nothing goes without a word.
use super::{
    dialog::{self, Layout},
    parse::{Ask, plain},
    rows::{close, ended, mended, squashed},
};
use std::ops::Range;

/// What an agent asks to be allowed.
#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub(crate) struct Facts {
    /// In one word: "Run", "Edit", "Fetch".
    pub(crate) verb: &'static str,
    /// The command as its terminal breaks it, or the files or the address.
    pub(crate) subject: Vec<String>,
    /// The folder, when the program names it.
    pub(crate) place: Option<String>,
    /// Every other line, in the order of the terminal.
    pub(crate) notes: Vec<Note>,
    /// The subject in a line, with a sign for the end of each row: there a
    /// command may end, and a comment does.
    line: String,
    /// A row of the subject may go on in the next one: nobody can tell from
    /// the rows whether a command, a word or nothing ended there.
    pub(crate) broken: bool,
}

impl Facts {
    pub(crate) fn new(verb: &'static str, subject: Vec<String>) -> Self {
        Self {
            verb,
            subject,
            place: None,
            notes: Vec::new(),
            line: String::new(),
            broken: false,
        }
    }

    /// The command, the files or the address in a line.
    pub(crate) fn in_a_line(&self) -> &str {
        &self.line
    }

    /// Notes what the rows of the subject tell of where it ends, in a terminal
    /// `width` columns wide. With `set_in` its program sets what goes on in by
    /// a space.
    fn join(&mut self, width: usize, set_in: bool) {
        let mut line = self.subject.first().cloned().unwrap_or_default();
        for pair in self.subject.windows(2) {
            let goes_on = pair[1].starts_with(' ');
            let whole = ended(&pair[0], &pair[1], width) || set_in && !goes_on;
            self.broken |= !whole;
            match !whole && set_in {
                true => line.push_str(&pair[1]),
                false => {
                    line.push_str(" ↵ ");
                    line.push_str(&pair[1]);
                }
            }
        }
        self.line = line;
    }

    /// For the screen: gaps that no row has room for are told in words.
    fn closed(mut self) -> Self {
        self.subject.iter_mut().for_each(|row| *row = close(row));
        self.line = close(&self.line);
        for note in &mut self.notes {
            let (Note::Why(words) | Note::Change(words) | Note::Told(words)) = note;
            *words = close(words);
        }
        self
    }
}

/// A line of a question that is not what it is about.
#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub(crate) enum Note {
    /// The agent's own words for it.
    Why(String),
    /// A row of the change to a file.
    Change(String),
    /// What the program says of it, such as a warning.
    Told(String),
}

/// Text in which `words` stand, at whatever place the terminal broke it.
fn is(lines: &[String], words: &str) -> bool {
    squashed(lines.iter().map(String::as_str)) == squashed([words])
}

/// The lines before a known ending of the question.
fn before<'a>(lines: &'a [String], ending: &str) -> Option<&'a [String]> {
    (0..lines.len())
        .rev()
        .find(|at| is(&lines[*at..], ending))
        .map(|at| &lines[..at])
}

fn changes(rows: Vec<String>) -> impl Iterator<Item = Note> {
    rows.into_iter().map(Note::Change)
}

/// The lines of a dialog, and which of them stand under an empty row.
struct Question<'a> {
    of: &'a Ask,
    /// The first line of the question among those of `of`.
    start: usize,
    lines: &'a [String],
    gaps: Vec<usize>,
}

impl Question<'_> {
    /// Where the lines end that stand together from `at` on.
    fn end_of(&self, at: usize) -> usize {
        let next = self.gaps.iter().find(|gap| **gap > at);
        next.copied().unwrap_or(self.lines.len())
    }

    /// Lines as the terminal has them: the spaces before them and the empty
    /// rows among them decide what a command or a change does.
    fn rows(&self, range: Range<usize>) -> Vec<String> {
        self.of
            .rows(self.start + range.start..self.start + range.end)
    }

    fn told(&self, lines: &[String]) -> Option<Note> {
        (!lines.is_empty()).then(|| Note::Told(mended(lines, self.of.columns)))
    }

    fn why(&self, lines: &[String]) -> Option<Note> {
        (!lines.is_empty()).then(|| Note::Why(mended(lines, self.of.columns)))
    }
}

/// What Claude Code says when it leaves out the folder: nothing.
const LOW: &str = "The terminal is low and may leave out the folder";

/// A title, what the agent says, the subject between two dashed lines, what
/// the program says, and the question.
fn claude(ask: &Question, (from, to): (usize, usize)) -> Option<Facts> {
    let lines = ask.lines;
    let (head, body, tail) = (&lines[1..from], &lines[from..to], &lines[to..]);
    let title = lines.first()?.as_str();
    match title {
        "Bash command" | "PowerShell command" => {
            let mut tail = before(tail, "Do you want to proceed?")?;
            let mut facts = Facts::new("Run", ask.rows(from..to));
            facts.notes.extend(ask.why(head));
            if tail
                .first()
                .is_some_and(|line| line.starts_with("Runs in "))
            {
                // Claude Code shortens a long path in its middle. A second
                // row right under it is one that nobody here understands.
                if ask.end_of(to).min(to + tail.len()) > to + 1 {
                    return None;
                }
                facts.place = tail[0].strip_prefix("Runs in ").map(str::to_owned);
                tail = &tail[1..];
            } else if ask.of.closed {
                facts.notes.push(Note::Told(LOW.to_owned()));
            }
            facts.notes.extend(ask.told(tail));
            Some(facts)
        }
        "Edit file" | "Create file" | "Overwrite file" => {
            let file = squashed(head.iter().map(String::as_str));
            let name = file.rsplit('/').next().filter(|name| !name.is_empty())?;
            let (verb, asks) = match title {
                "Create file" => ("Create", "Do you want to create "),
                "Edit file" => ("Edit", "Do you want to make this edit to "),
                _ => ("Overwrite", "Do you want to overwrite "),
            };
            let tail = before(tail, &format!("{asks}{name}?"))?;
            let mut facts = Facts::new(verb, head.to_vec());
            let rows = changes(ask.rows(from..to));
            facts.notes.extend(rows.chain(ask.told(tail)));
            Some(facts)
        }
        "Read file" => {
            let tail = before(tail, "Do you want to proceed?")?;
            let file = body.concat();
            let file = file.strip_prefix("Read(")?.strip_suffix(')')?;
            let mut facts = Facts::new("Read", vec![file.to_owned()]);
            let why = ask.why(head).into_iter();
            facts.notes.extend(why.chain(ask.told(tail)));
            Some(facts)
        }
        "Fetch" => {
            let ending = "Do you want to allow Claude to fetch this content?";
            let tail = before(tail, ending)?;
            let prompt = body.iter().position(|line| line.starts_with("prompt:"))?;
            let address = body[..prompt].concat();
            let address = address.strip_prefix("url:")?.trim_start();
            let host = address.split("//").nth(1)?.split('/').next()?;
            let says = format!("Claude wants to fetch content from {host}");
            let mut facts = Facts::new("Fetch", vec![address.to_owned()]);
            let head = ask.why(head).filter(|_| !is(head, &says));
            let asks = ask.why(&body[prompt..]);
            facts
                .notes
                .extend(head.into_iter().chain(asks).chain(ask.told(tail)));
            Some(facts)
        }
        _ => None,
    }
}

/// On the machine Codex itself runs on; it says so of every command.
const HERE: &str = "Environment: local";

/// The lines Codex names, each with the rows it goes on in. The reason needs
/// no name: it is what stands there for every program. `None` when one has no
/// name.
fn named(lines: &[String], width: usize) -> Option<Vec<Note>> {
    const NAMES: [&str; 5] = [
        "Environment: ",
        "Input: ",
        "Permission rule: ",
        "Reason: ",
        "Thread: ",
    ];
    let mut told: Vec<Vec<String>> = Vec::new();
    for line in lines {
        if NAMES.iter().any(|name| line.starts_with(name)) {
            told.push(vec![line.clone()]);
        } else {
            told.last_mut()?.push(line.clone());
        }
    }
    let words = told.iter().map(|lines| mended(lines, width));
    let notes = words.map(|words| Note::Why(words.trim_start_matches("Reason: ").to_owned()));
    Some(notes.collect())
}

/// The question first, then lines with a name each; a command comes last.
fn codex(ask: &Question) -> Option<Facts> {
    let title = ask.lines.first()?;
    let width = ask.of.columns;
    // A command, or words of the agent above, can hold a title as well.
    if ask.lines[1..].iter().any(|line| dialog::is_title(line)) {
        return None;
    }
    let here = ask.lines.get(1).is_some_and(|line| line == HERE) && ask.end_of(1) == 2;
    let from = 1 + usize::from(here);
    let rest = &ask.lines[from..];
    let mut facts = Facts::new("Run", Vec::new());
    match title.as_str() {
        "Would you like to run the following command?" => {
            // It stands apart: a reason may have a row that begins with `$`.
            let begins = |at: &&usize| ask.lines[**at].starts_with("$ ");
            let at = *ask.gaps.iter().find(begins)?;
            facts.notes = named(ask.lines.get(from..at)?, width)?;
            facts.subject = ask.rows(at..ask.lines.len());
            let command = facts.subject.first_mut()?;
            command.drain(.."$ ".len());
        }
        "Would you like to make the following edits?" => {
            facts.verb = "Edit";
            for line in rest {
                match line.strip_prefix("Destination:") {
                    // A long path has its rows to itself.
                    Some("") => {}
                    Some(file) => facts.subject.push(file.trim_start().to_owned()),
                    // The end of a long path.
                    None if !facts.subject.is_empty() => facts.subject.push(line.clone()),
                    None if line == "Description: Apply proposed file edits" => {}
                    None => {
                        let line = line.trim_start_matches("Description: ");
                        facts.notes.push(Note::Why(line.to_owned()));
                    }
                }
            }
        }
        title => {
            let host = title.strip_prefix(dialog::NETWORK)?;
            facts.verb = "Connect to";
            facts.subject.push(host.strip_suffix("\"?")?.to_owned());
            facts.notes = named(rest, width)?;
        }
    }
    (!facts.subject.is_empty()).then_some(facts)
}

/// `cargo test  1 of 3`: how many more questions this agent has.
fn counted(head: &str) -> (&str, Option<&str>) {
    let number = |word: &str| !word.is_empty() && word.bytes().all(|b| b.is_ascii_digit());
    head.rsplit_once("  ")
        .filter(|(_, count)| {
            let (index, total) = count.split_once(" of ").unwrap_or_default();
            number(index) && number(total)
        })
        .map_or((head, None), |(head, count)| (head.trim_end(), Some(count)))
}

/// Whether `text`, cut at its end or not, says again what `whole` says.
fn repeats(text: &str, whole: &[String]) -> bool {
    let whole = squashed(whole.iter().map(String::as_str));
    let short = text.trim_end_matches('…');
    let short = short.strip_suffix("...").unwrap_or(short);
    whole.contains(&squashed([short]))
}

/// A line with the tool and its subject, a box, and the question.
fn gemini(ask: &Question, (from, to): (usize, usize)) -> Option<Facts> {
    let lines = ask.lines;
    let (head, body, tail) = (&lines[..from], &lines[from..to], &lines[to..]);
    let [head] = head else { return None };
    let (tool, head) = head.strip_prefix("? ")?.split_once("  ")?;
    let (head, count) = counted(head);
    let mut notes = Vec::new();
    let (verb, subject);
    match tool {
        "Shell" => {
            let at = tail
                .iter()
                .position(|line| line == "Allow execution of [Shell]?")?;
            if !repeats(head, body) {
                notes.push(Note::Why(head.to_owned()));
            }
            notes.extend(
                [ask.told(&tail[..at]), ask.told(&tail[at + 1..])]
                    .into_iter()
                    .flatten(),
            );
            (verb, subject) = ("Run", ask.rows(from..to));
        }
        "Edit" | "WriteFile" => {
            let tail = before(tail, "Apply this change?")?;
            let file;
            if let Some(path) = head.strip_prefix("Writing to ") {
                (verb, file) = ("Write", path);
            } else if let Some(path) = head.strip_prefix("Create ") {
                (verb, file) = ("Create", path);
            } else {
                let (path, change) = head.split_once(": ")?;
                (verb, file) = ("Edit", path);
                let sides = change.split_once(" => ").unwrap_or((change, ""));
                if !(repeats(sides.0, body) && repeats(sides.1, body)) {
                    notes.push(Note::Why(change.to_owned()));
                }
            }
            // The end of a path that was cut is only in the terminal's list.
            if file.ends_with('…') {
                return None;
            }
            notes.extend(changes(ask.rows(from..to)).chain(ask.told(tail)));
            subject = vec![file.to_owned()];
        }
        _ => return None,
    }
    notes.extend(count.map(|count| Note::Told(count.to_owned())));
    Some(Facts {
        notes,
        ..Facts::new(verb, subject)
    })
}

impl Ask {
    /// The question without the empty input line under it, and without the
    /// keys and the state that a program writes below that line.
    pub(crate) fn without_input(&self) -> Self {
        let mut ask = self.clone();
        if let Some(input) = self.input.filter(|input| *input > 0) {
            ask.lines.truncate(input);
            ask.indents.truncate(input);
        }
        ask
    }

    /// Whether the first answer allows it and the last one refuses it.
    fn asks_to_be_allowed(&self) -> bool {
        let says = |choice: Option<&super::Choice>, word: &str| {
            let short = choice.and_then(super::Choice::short);
            short.is_some_and(|short| short.word == word)
        };
        says(self.choices.first(), "Allow") && says(self.choices.last(), "Deny")
    }

    /// What decides this question, when it is a permission prompt of a known
    /// program and every part of it was recognised.
    pub(crate) fn facts(&self) -> Option<Facts> {
        self.found().map(Facts::closed)
    }

    /// The same with every space.
    fn found(&self) -> Option<Facts> {
        if self.hidden || !self.asks_to_be_allowed() {
            return None;
        }
        let start = self.range().start;
        let inside = |at: &usize| at.checked_sub(start);
        let ask = Question {
            of: self,
            start,
            lines: self.question(),
            gaps: self.gaps.iter().filter_map(inside).collect(),
        };
        let parts: Vec<usize> = self.parts.iter().filter_map(inside).collect();
        let both = match parts[..] {
            [from, to] if (1..to).contains(&from) && to < ask.lines.len() => Some((from, to)),
            _ => None,
        };
        let layout = self.layout?;
        let mut facts = match layout {
            Layout::Ruled => claude(&ask, both?),
            Layout::Boxed => gemini(&ask, both?),
            Layout::Titled => codex(&ask),
        }?;
        // Claude Code sets the rest of a row it broke in by a space.
        let set_in = layout == Layout::Ruled && facts.verb == "Run";
        facts.join(self.columns, set_in);
        let says = facts.subject.iter().any(|row| !row.is_empty());
        says.then_some(facts)
    }

    /// What the command may do that cannot be taken back. A change to a file
    /// is shown itself, and a repository keeps the old one. A prompt of which
    /// not every part is known may hold a command anywhere.
    pub(super) fn find_risk(&self) -> Option<super::Risk> {
        let title = self.question().first()?;
        let powershell = plain(title) == "PowerShell command";
        let of = |rows: &[String]| super::risk::of_rows(rows, self.columns, powershell);
        match self.found() {
            Some(facts) if facts.verb == "Run" => of(&facts.subject),
            Some(_) => None,
            None => {
                let runs = match self.layout {
                    Some(Layout::Ruled) => title.ends_with(" command"),
                    Some(Layout::Boxed) => title.starts_with("? Shell"),
                    Some(Layout::Titled) => title.contains(" run "),
                    None => true,
                };
                // `[y/N]`: a yes and a no by themselves.
                let line = |choice: &super::Choice| choice.press == super::Press::Line;
                let line = !self.choices.is_empty() && self.choices.iter().all(line);
                let known = runs && (line || self.asks_to_be_allowed());
                let rows = self.question().iter().map(|row| match self.layout {
                    Some(_) => row.clone(),
                    // The mark of a message is no word of a command.
                    None => plain(row).to_owned(),
                });
                known.then(|| of(&rows.collect::<Vec<_>>()))?
            }
        }
    }
}

#[cfg(test)]
#[path = "facts_tests.rs"]
mod tests;
