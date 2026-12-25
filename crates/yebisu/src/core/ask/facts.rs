//! What decides a permission question, for the prompts of Claude Code, Codex
//! and Gemini CLI: what the agent wants to do, to what, and where.
//!
//! The layouts are those the programs draw in December 2026: Claude Code
//! 2.1.358 as it runs, Codex and Gemini CLI from their sources and snapshots.
//! A prompt is only read when all of its fixed words stand where that program
//! puts them; anything else is no `Facts` and is shown whole. Fixed words are
//! left out on an exact match alone, and every other line of the question is
//! in one of the parts, so that nothing goes without a word.
use super::parse::{Ask, squashed};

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
}

impl Facts {
    /// What the command may do that cannot be taken back. A change to a file
    /// is shown itself, and a repository keeps the old one.
    pub(crate) fn risk(&self) -> Option<super::Risk> {
        (self.verb == "Run")
            .then(|| super::risk::of_rows(&self.subject))
            .flatten()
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

/// A program that leaves lines of its question out says so in this way. Then
/// only the terminal, made higher, has it all.
fn hides(line: &str) -> bool {
    line.contains("hidden (") && line.contains("...")
}

/// What a program writes where the next message goes: the input line while
/// nobody typed there, and the keys below it. It is no part of a question.
fn waits_for_text(line: &str) -> bool {
    const LINES: [&str; 8] = [
        "? for shortcuts",
        "› Ask Codex to do anything",
        "> Type your message",
        "⏵⏵ accept edits on (shift+tab to cycle)",
        "⏵⏵ auto mode on (shift+tab to cycle)",
        "⏸ manual mode on · ? for shortcuts",
        "⏸ plan mode on (shift+tab to cycle)",
        "shift+tab to cycle",
    ];
    LINES.contains(
        &line
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .as_str(),
    )
}

/// Text in which `words` stand, at whatever place the terminal broke it.
fn is(lines: &[String], words: &str) -> bool {
    squashed(lines.iter().map(String::as_str)) == squashed([words])
}

/// Prose that the terminal broke into rows, as one text.
fn joined(lines: &[String]) -> String {
    let mut text = String::new();
    for line in lines {
        let wide = |c: Option<char>| c.is_some_and(|c| c >= '\u{2e80}');
        if !text.is_empty() && !(wide(text.chars().next_back()) && wide(line.chars().next())) {
            text.push(' ');
        }
        text.push_str(line);
    }
    text
}

/// The lines before a known ending of the question.
fn before<'a>(lines: &'a [String], ending: &str) -> Option<&'a [String]> {
    (0..lines.len())
        .rev()
        .find(|at| is(&lines[*at..], ending))
        .map(|at| &lines[..at])
}

fn told(lines: &[String]) -> Option<Note> {
    (!lines.is_empty()).then(|| Note::Told(joined(lines)))
}

fn why(lines: &[String]) -> Option<Note> {
    (!lines.is_empty()).then(|| Note::Why(joined(lines)))
}

fn changes(lines: &[String]) -> impl Iterator<Item = Note> {
    lines.iter().cloned().map(Note::Change)
}

/// A title, what the agent says, the subject between two dashed lines, what
/// the program says, and the question.
fn claude(title: &str, lines: &[String], (from, to): (usize, usize)) -> Option<Facts> {
    let (head, body, tail) = (&lines[1..from], &lines[from..to], &lines[to..]);
    let facts = |verb, subject| Facts {
        verb,
        subject,
        place: None,
        notes: Vec::new(),
    };
    match title {
        "Bash command" | "PowerShell command" => {
            let mut tail = before(tail, "Do you want to proceed?")?;
            let mut facts = facts("Run", body.to_vec());
            if let Some((first, rest)) = tail.split_first()
                && let Some(folder) = first.strip_prefix("Runs in ")
            {
                facts.place = Some(folder.to_owned());
                tail = rest;
            }
            facts.notes.extend(why(head).into_iter().chain(told(tail)));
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
            let mut facts = facts(verb, head.to_vec());
            facts.notes.extend(changes(body).chain(told(tail)));
            Some(facts)
        }
        "Read file" => {
            let tail = before(tail, "Do you want to proceed?")?;
            let file = body.concat();
            let file = file.strip_prefix("Read(")?.strip_suffix(')')?;
            let mut facts = facts("Read", vec![file.to_owned()]);
            facts.notes.extend(why(head).into_iter().chain(told(tail)));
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
            let mut facts = facts("Fetch", vec![address.to_owned()]);
            let head = why(head).filter(|_| !is(head, &says));
            let asks = why(&body[prompt..]);
            facts
                .notes
                .extend(head.into_iter().chain(asks).chain(told(tail)));
            Some(facts)
        }
        _ => None,
    }
}

/// The lines Codex names, each with the rows it goes on in. The reason needs
/// no name: it is what stands there for every program.
fn named(lines: &[String]) -> Vec<Note> {
    const NAMES: [&str; 5] = [
        "Environment: ",
        "Input: ",
        "Permission rule: ",
        "Reason: ",
        "Thread: ",
    ];
    let mut told: Vec<Vec<String>> = Vec::new();
    for line in lines {
        let named = NAMES.iter().any(|name| line.starts_with(name));
        match told.last_mut().filter(|_| !named) {
            Some(last) => last.push(line.clone()),
            None => told.push(vec![line.clone()]),
        }
    }
    let words = told.iter().map(|lines| joined(lines));
    words
        .map(|words| Note::Why(words.trim_start_matches("Reason: ").to_owned()))
        .collect()
}

/// The question first, then lines with a name each; a command comes last.
fn codex(lines: &[String]) -> Option<Facts> {
    let (title, rest) = lines.split_first()?;
    let mut facts = Facts {
        verb: "Run",
        subject: Vec::new(),
        place: None,
        notes: Vec::new(),
    };
    match title.as_str() {
        "Would you like to run the following command?" => {
            let at = rest.iter().position(|line| line.starts_with("$ "))?;
            facts.notes.extend(named(&rest[..at]));
            facts.subject = rest[at..].to_vec();
            let command = facts.subject.first_mut()?;
            command.drain(.."$ ".len());
        }
        "Would you like to make the following edits?" => {
            facts.verb = "Edit";
            for line in rest {
                match line.strip_prefix("Destination: ") {
                    Some(file) => facts.subject.push(file.to_owned()),
                    None if line == "Description: Apply proposed file edits" => {}
                    // The end of a long path, or of the description.
                    None if !facts.subject.is_empty() => facts.subject.push(line.clone()),
                    None => {
                        let line = line.trim_start_matches("Description: ");
                        facts.notes.push(Note::Why(line.to_owned()));
                    }
                }
            }
        }
        title => {
            let host = title.strip_prefix("Do you want to approve network access to \"")?;
            facts.verb = "Connect to";
            facts.subject.push(host.strip_suffix("\"?")?.to_owned());
            facts.notes.extend(named(rest));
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
fn gemini(lines: &[String], (from, to): (usize, usize)) -> Option<Facts> {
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
            notes.extend(told(&tail[..at]).into_iter().chain(told(&tail[at + 1..])));
            (verb, subject) = ("Run", body.to_vec());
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
            notes.extend(changes(body).chain(told(tail)));
            subject = vec![file.to_owned()];
        }
        _ => return None,
    }
    notes.extend(count.map(|count| Note::Told(count.to_owned())));
    Some(Facts {
        verb,
        subject,
        place: None,
        notes,
    })
}

/// Rows from the bottom in which a program has its input line.
const INPUT: usize = 4;

impl Ask {
    /// The question without the empty input line under it.
    pub(crate) fn without_input(&self) -> Self {
        let mut ask = self.clone();
        let from = self
            .question()
            .start
            .max(self.lines.len().saturating_sub(INPUT));
        for at in (from..self.lines.len()).rev() {
            if ask.lines.len() > 1 && waits_for_text(&self.lines[at]) {
                ask.lines.remove(at);
            }
        }
        ask
    }

    /// What decides this question, when it is a permission prompt of a known
    /// program and every part of it was recognised.
    pub(crate) fn facts(&self) -> Option<Facts> {
        // The first answer allows it and the last one refuses it.
        let short = |choice: Option<&super::Choice>| choice.and_then(super::Choice::short);
        if short(self.choices.first())?.word != "Allow"
            || short(self.choices.last())?.word != "Deny"
        {
            return None;
        }
        let start = self.start?;
        let lines = &self.lines[self.question()];
        if self.hidden || lines.iter().any(|line| hides(line)) {
            return None;
        }
        let parts = self.parts.iter().filter_map(|at| at.checked_sub(start));
        let parts: Vec<usize> = parts.filter(|at| (1..lines.len()).contains(at)).collect();
        let facts = match parts[..] {
            [] => codex(lines),
            [from, to] if from < to => {
                claude(lines.first()?, lines, (from, to)).or_else(|| gemini(lines, (from, to)))
            }
            _ => None,
        };
        facts.filter(|facts| facts.subject.iter().any(|line| !line.is_empty()))
    }
}

#[cfg(test)]
#[path = "facts_tests.rs"]
mod tests;
