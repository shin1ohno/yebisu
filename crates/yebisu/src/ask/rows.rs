//! What a card scrolls, prepared by the worker: one row for each line, so
//! the UI thread draws only the rows on screen however long a diff is.
//! Nothing is left out: a long line continues on the next row, and blank
//! lines that could push text out of sight are written as a count.
use super::{
    digest,
    flags::{Flag, Found, Place},
    model::{
        Card, Change, Choice, Look, Question, QuestionKind, Repeat, Reply, Sign, TerminalOnly,
    },
    segments::Segment,
    text::{self, Kind},
};
use std::{ops::Range, sync::Arc};

/// Characters of one row; the rest of the line continues on the next. Short
/// enough that a row is never taller than the smallest evidence pane.
const ROW_CHARS: usize = 400;
/// More blank lines than this in a row are written as a count.
const MAX_BLANK: usize = 2;
/// A label longer than this is also written in full with the evidence: its
/// button has two lines.
const BUTTON_CHARS: usize = 60;
/// Headings of a plan listed before it.
const MAX_OUTLINE: usize = 40;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tone {
    Title,
    Prose,
    Code,
    Add,
    Remove,
}

/// A section's heading; the UI supplies its words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Heading {
    Command,
    /// The agent's own words about its call.
    AgentNote,
    Files(usize),
    File {
        path: Arc<str>,
        change: Change,
        added: usize,
        removed: usize,
        note: Arc<str>,
    },
    Outline,
    Plan,
    Details,
    /// What Yes also allows.
    Grants,
    /// What this choice also allows, or its words in full.
    Choice(Arc<str>),
    Extra(Arc<str>),
    Ask {
        number: usize,
        header: Arc<str>,
    },
    TerminalText,
    Context,
    /// Labels only the agent's own dialog offers.
    TerminalOnly,
}

/// What the card says about what it cannot know.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Said {
    /// The dialog was not read: it may hold a warning.
    MayWarn,
    /// The request does not say whether the command leaves the sandbox.
    MayLeaveSandbox,
    /// The terminal may offer more choices.
    MayOffer,
    /// Closing the terminal does not stop this agent.
    GoesOn,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Line {
    pub(crate) tone: Tone,
    pub(crate) text: Arc<str>,
    /// The rest of the row before, not a line of its own.
    pub(crate) continued: bool,
    /// Its number in the new file, or in the command.
    pub(crate) number: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Row {
    Heading(Heading),
    Line(Line),
    Blank(usize),
    Said(Said),
}

/// A row that something points at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Mark {
    pub(crate) row: usize,
    pub(crate) flag: Flag,
}

/// The rows of a card.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Evidence {
    pub(crate) rows: Vec<Row>,
    /// The rows an approval is about: the command, the diffs, the plan, or
    /// the input of another tool.
    pub(crate) judged: Range<usize>,
    pub(crate) marks: Vec<Mark>,
}

impl Evidence {
    fn heading(&mut self, heading: Heading) {
        self.rows.push(Row::Heading(heading));
    }

    fn text(&mut self, text: &str, tone: Tone) {
        let mut blank = 0;
        for line in text.trim_end().lines() {
            if line.trim().is_empty() {
                blank += 1;
                continue;
            }
            self.blank(&mut blank);
            self.line(line, tone, None);
        }
    }

    fn blank(&mut self, blank: &mut usize) {
        if *blank > 0 {
            self.rows
                .push(Row::Blank(if *blank > MAX_BLANK { *blank } else { 1 }));
            *blank = 0;
        }
    }

    fn line(&mut self, line: &str, tone: Tone, number: Option<u64>) {
        let mut rest = line;
        let mut continued = false;
        loop {
            let end = rest
                .char_indices()
                .nth(ROW_CHARS)
                .map_or(rest.len(), |(index, _)| index);
            let (head, tail) = rest.split_at(end);
            self.rows.push(Row::Line(Line {
                tone,
                text: head.into(),
                continued,
                number: number.filter(|_| !continued),
            }));
            if tail.is_empty() {
                break;
            }
            rest = tail;
            continued = true;
        }
    }

    /// What Yes also allows and the input fields nobody explains belong to
    /// what an approval is about: they stand right behind it and count as
    /// unseen like the rest of it.
    fn beside(&mut self, question: &Question, said: &[Said]) {
        if self.judged.is_empty() {
            self.judged.start = self.rows.len();
        }
        if !question.grants.is_empty() {
            self.heading(Heading::Grants);
            for grant in &question.grants {
                self.text(grant, Tone::Code);
            }
        }
        for (name, text) in &question.extra {
            self.heading(Heading::Extra(name.as_str().into()));
            self.text(text, Tone::Code);
        }
        self.judged.end = self.rows.len();
        let near = |said: &&Said| matches!(said, Said::MayWarn | Said::MayLeaveSandbox);
        let near = said.iter().filter(near);
        self.rows.extend(near.map(|said| Row::Said(*said)));
    }

    /// Lines the owner has not had on the screen, of those an approval is
    /// about. A file without lines is its heading.
    pub(crate) fn unseen(&self, painted: &[bool]) -> usize {
        self.judged
            .clone()
            .filter(|row| {
                let counts = match self.rows.get(*row) {
                    Some(Row::Line(_) | Row::Blank(_)) => true,
                    Some(Row::Heading(Heading::File { added, removed, .. })) => {
                        added + removed == 0
                    }
                    _ => false,
                };
                counts && !painted.get(*row).copied().unwrap_or(false)
            })
            .count()
    }

    /// The last lines of what an approval is about: they stay in sight when
    /// it is longer than the pane.
    pub(crate) fn tail(&self) -> Vec<Arc<str>> {
        const TAIL: usize = 2;
        let rows = self.rows.get(self.judged.clone()).unwrap_or_default();
        let lines = rows.iter().rev().filter_map(|row| match row {
            Row::Line(line) => Some(line.text.clone()),
            _ => None,
        });
        let mut tail = lines.take(TAIL).collect::<Vec<_>>();
        tail.reverse();
        tail
    }

    /// The row a recommendation points at, if that line is on this card.
    pub(crate) fn place(&self, look: &Look) -> Option<usize> {
        let mut here = look.path.is_empty();
        self.rows.iter().position(|row| match row {
            Row::Heading(Heading::File { path, .. }) => {
                here = path.as_ref() == look.path
                    || path
                        .strip_suffix(look.path.as_str())
                        .is_some_and(|folder| !look.path.is_empty() && folder.ends_with('/'));
                false
            }
            Row::Heading(_) => {
                here = look.path.is_empty();
                false
            }
            Row::Line(line) => here && line.number == Some(look.line) && line.tone != Tone::Remove,
            Row::Blank(_) | Row::Said(_) => false,
        })
    }
}

/// An answer word for word, for the second step of one that the buttons cut:
/// every question with what is ticked and written for it, or the choice with
/// its words and with all that it allows from now on.
pub(crate) fn spelled(card: &Card, reply: &Reply) -> Vec<Row> {
    let mut out = Evidence::default();
    let clean = |text: &str| text::clean(text, Kind::Prose).text;
    if let Some(choice) = card
        .choice(&reply.choice)
        .filter(|_| reply.answers.is_empty())
    {
        out.text(&choice.label, Tone::Title);
        for grant in &choice.grants {
            out.text(grant, Tone::Code);
        }
        if let Some(words) = &reply.text {
            out.text(&clean(words), Tone::Prose);
        }
    }
    for (ask, given) in card.question.asks.iter().zip(&reply.answers) {
        out.text(&ask.question, Tone::Title);
        for option in given.options.iter().filter_map(|at| ask.options.get(*at)) {
            out.text(&format!("• {}", option.label), Tone::Prose);
        }
        if !given.text.trim().is_empty() {
            out.text(&clean(&given.text), Tone::Prose);
        }
    }
    out.rows
}

pub(crate) fn build(
    question: &Question,
    choices: &[Choice],
    terminal_only: &[TerminalOnly],
    segments: &[Segment],
    flags: &[Found],
    said: &[Said],
) -> Evidence {
    let mut out = Evidence::default();
    let mark = |out: &mut Evidence, row: usize, place: Place| {
        out.marks.extend(
            flags
                .iter()
                .filter(|found| found.place == place)
                .map(|found| Mark {
                    row,
                    flag: found.flag,
                }),
        );
    };
    if !question.command.trim().is_empty() {
        out.heading(Heading::Command);
        let start = out.rows.len();
        let (mut blank, mut number) = (0, 0);
        for (index, segment) in segments.iter().enumerate() {
            number += u64::from(!segment.joined);
            if segment.text.trim().is_empty() {
                blank += 1;
                continue;
            }
            out.blank(&mut blank);
            let row = out.rows.len();
            mark(&mut out, row, Place::Segment(index));
            let text = if segment.joined {
                format!("  {}", segment.text)
            } else {
                segment.text.clone()
            };
            let number = (!segment.joined).then_some(number);
            out.line(&text, Tone::Code, number);
        }
        out.judged = start..out.rows.len();
        out.beside(question, said);
    }
    let command = !out.judged.is_empty();
    if !question.agent_note.trim().is_empty() {
        out.heading(Heading::AgentNote);
        out.text(&question.agent_note, Tone::Prose);
    }
    files(&mut out, question, &mark);
    if question.kind == QuestionKind::Plan {
        plan(&mut out, &question.body);
    } else if !question.body.trim().is_empty() {
        out.heading(Heading::Details);
        let start = out.rows.len();
        out.text(&question.body, Tone::Prose);
        if out.judged.is_empty() {
            out.judged = start..out.rows.len();
        }
    }
    if !command && (!out.judged.is_empty() || question.asks.is_empty()) {
        out.beside(question, said);
    }
    for choice in choices {
        let long = choice.label.chars().count() > BUTTON_CHARS;
        if !choice.grants.is_empty() || long {
            out.heading(Heading::Choice(choice.label.as_str().into()));
            for grant in &choice.grants {
                out.text(grant, Tone::Code);
            }
        }
    }
    for (index, ask) in question.asks.iter().enumerate() {
        out.heading(Heading::Ask {
            number: index + 1,
            header: ask.header.as_str().into(),
        });
        out.text(&ask.question, Tone::Title);
        for option in &ask.options {
            out.text(&format!("• {}", option.label), Tone::Prose);
            for text in [&option.description, &option.preview] {
                if !text.trim().is_empty() {
                    out.text(
                        &format!("    {}", text.replace('\n', "\n    ")),
                        Tone::Prose,
                    );
                }
            }
        }
    }
    if out.judged.is_empty() && !question.asks.is_empty() {
        // Nothing here is approved: the options are all there is to judge.
        out.beside(question, said);
        out.judged = 0..0;
    }
    if !question.terminal_text.trim().is_empty() {
        out.heading(Heading::TerminalText);
        out.text(&question.terminal_text, Tone::Code);
    }
    if !question.context.trim().is_empty() {
        out.heading(Heading::Context);
        out.text(&question.context, Tone::Prose);
    }
    if !terminal_only.is_empty() {
        out.heading(Heading::TerminalOnly);
        for label in terminal_only {
            let number = label.n.map_or_else(String::new, |n| format!("{n}. "));
            out.text(&format!("{number}{}", label.label), Tone::Prose);
        }
    }
    let last = said
        .iter()
        .filter(|said| matches!(said, Said::MayOffer | Said::GoesOn));
    out.rows.extend(last.map(|said| Row::Said(*said)));
    out
}

/// The files: a table when there are several, then each one's hunks.
/// Generated lock files come last, so they do not stand before what a person
/// wrote.
fn files(out: &mut Evidence, question: &Question, mark: &impl Fn(&mut Evidence, usize, Place)) {
    if question.files.is_empty() {
        return;
    }
    let mut order = (0..question.files.len()).collect::<Vec<_>>();
    order.sort_by_key(|index| is_lock_file(&question.files[*index].path));
    if order.len() > 1 {
        out.heading(Heading::Files(order.len()));
        for index in &order {
            let file = &question.files[*index];
            let (added, removed) = (file.count(Sign::Added), file.count(Sign::Removed));
            let change = match file.change {
                Change::Add => 'A',
                Change::Edit => 'M',
                Change::Delete => 'D',
                Change::Move => 'R',
            };
            let line = format!("{change} {}  +{added} −{removed}", file.path);
            out.text(&line, Tone::Code);
        }
    }
    let start = out.rows.len();
    for index in order {
        let file = &question.files[index];
        let row = out.rows.len();
        mark(out, row, Place::File(index));
        out.heading(Heading::File {
            path: file.path.as_str().into(),
            change: file.change,
            added: file.count(Sign::Added),
            removed: file.count(Sign::Removed),
            note: file.note.as_str().into(),
        });
        for (number, hunk) in file.hunks.iter().enumerate() {
            if number > 0 {
                out.rows.push(Row::Blank(1));
            }
            let mut at = hunk.new_start;
            for (sign, text) in &hunk.lines {
                let (tone, prefix) = match sign {
                    Sign::Same => (Tone::Code, ' '),
                    Sign::Added => (Tone::Add, '+'),
                    Sign::Removed => (Tone::Remove, '-'),
                };
                let numbered = *sign != Sign::Removed;
                out.line(&format!("{prefix} {text}"), tone, numbered.then_some(at));
                at += u64::from(numbered);
            }
        }
    }
    if out.judged.is_empty() {
        out.judged = start..out.rows.len();
    }
}

fn plan(out: &mut Evidence, body: &str) {
    let mut code = false;
    let headings = body
        .lines()
        .filter(|line| {
            code ^= line.trim_start().starts_with("```");
            !code && line.starts_with('#')
        })
        .take(MAX_OUTLINE)
        .collect::<Vec<_>>();
    if headings.len() > 1 {
        out.heading(Heading::Outline);
        for heading in headings {
            out.text(heading, Tone::Prose);
        }
    }
    out.heading(Heading::Plan);
    let start = out.rows.len();
    out.text(body, Tone::Prose);
    out.judged = start..out.rows.len();
}

fn is_lock_file(path: &str) -> bool {
    matches!(
        path.rsplit('/').next().unwrap_or(path),
        "Cargo.lock"
            | "Gemfile.lock"
            | "bun.lock"
            | "composer.lock"
            | "go.sum"
            | "package-lock.json"
            | "pnpm-lock.yaml"
            | "poetry.lock"
            | "uv.lock"
            | "yarn.lock"
    )
}

/// How the question right before the choices begins.
const ASKS: [&str; 2] = ["Do you want", "Would you like"];

fn squeeze(text: &str) -> String {
    text.chars()
        .filter(|ch| !ch.is_whitespace() && !matches!(ch, '│' | '▏' | '▎' | '⎿'))
        .collect()
}

/// The lines the agent's own dialog shows between a command and the choices:
/// a reason or a warning that no hook tells. Empty when the dialog was not
/// read or has none. Where the command is not found in it, all of it is
/// told: a warning must not be lost. A dialog about files shows their
/// changes there, so it is only drawn with the evidence.
pub(crate) fn terminal_says(question: &Question) -> Vec<String> {
    if question.command.trim().is_empty() {
        return Vec::new();
    }
    let lines = question.terminal_text.lines().collect::<Vec<_>>();
    let starts = |line: &str, words: &[&str]| {
        let line = line.trim_start_matches(|ch: char| ch.is_whitespace() || "❯›>│".contains(ch));
        words.iter().any(|word| line.starts_with(word))
    };
    // The last question, and the first number after it: a command can hold a
    // numbered list. Older dialogs do not number their choices.
    let numbered = |line: &&str| starts(line, &["1. ", "1) "]);
    let end = match lines.iter().rposition(|line| starts(line, &ASKS)) {
        Some(ask) => {
            let number = lines[ask..].iter().position(numbered);
            ask + number.unwrap_or(0)
        }
        None => lines.iter().rposition(numbered).unwrap_or(lines.len()),
    };
    // Each line of the dialog uses up a piece of one part of the call, once.
    // So words the agent repeats in its own description or in a comment do
    // not stand for the line the terminal adds.
    let command = squeeze(&question.command);
    let mut parts = vec![command.clone(), squeeze(&question.agent_note)];
    for (name, text) in &question.extra {
        parts.push(format!("{}:{}", squeeze(name), squeeze(text)));
    }
    let own_lines = question.command.lines().map(squeeze).collect::<Vec<_>>();
    let mut of_the_command = false;
    let mut last = None;
    for (at, line) in lines[..end].iter().enumerate() {
        let line = squeeze(line);
        let long = line.chars().count() > 2;
        if line.is_empty() {
            continue;
        }
        let used = parts.iter_mut().enumerate().find_map(|(part, left)| {
            let whole = part == 0 && !command.is_empty() && *left == command;
            if (long && left.contains(&line)) || *left == line {
                *left = left.replacen(&line, "", 1);
            } else if whole && command.chars().count() > 2 && line.contains(&command) {
                left.clear();
            } else if part != 0 || !own_lines.contains(&line) {
                return None;
            }
            Some(part)
        });
        if let Some(part) = used {
            of_the_command |= part == 0;
            last = Some(at);
        }
    }
    let after = last.filter(|_| of_the_command).map_or(0, |last| last + 1);
    lines[after..end]
        .iter()
        .map(|line| line.trim_matches(|ch: char| ch.is_whitespace() || ch == '│'))
        .filter(|line| line.chars().any(char::is_alphanumeric))
        .filter(|line| !(starts(line, &ASKS) && line.ends_with('?')))
        .map(str::to_owned)
        .collect()
}

/// Words before a command that are not the command.
const PREFIXES: [&str; 6] = ["command", "env", "exec", "nohup", "sudo", "time"];
/// Programs whose first argument says what they do.
const VERBS: [&str; 14] = [
    "apt", "brew", "bun", "cargo", "docker", "gh", "git", "go", "just", "kubectl", "make", "npm",
    "pnpm", "yarn",
];
const LABEL_CHARS: usize = 60;

/// The kind of `question`, for "asked N times". A form or a plan has none:
/// its words are its own.
pub(crate) fn repeat(agent: &str, question: &Question) -> Option<Repeat> {
    let label = if !question.command.trim().is_empty() {
        command_word(&question.command)?
    } else {
        path_glob(&question.files.first()?.path)?
    };
    let label = text::line(&label, LABEL_CHARS).text;
    let named = format!("{agent}\0{}\0{label}", question.tool);
    let key = digest::hex(named.as_bytes()).chars().take(16).collect();
    Some(Repeat { key, label })
}

fn command_word(command: &str) -> Option<String> {
    let mut words = command.split_whitespace().peekable();
    loop {
        let word = words.next()?;
        let assignment = word
            .split_once('=')
            .is_some_and(|(name, _)| !name.is_empty() && !name.contains(['/', '-', '"', '\'']));
        if assignment || PREFIXES.contains(&word) {
            continue;
        }
        if word == "cd" {
            // `cd folder && command`: the command is what is asked about.
            if words.any(|word| word.ends_with(';') || matches!(word, "&&" | ";"))
                && words.peek().is_some()
            {
                continue;
            }
            return Some("cd".into());
        }
        let program = word.rsplit('/').next().unwrap_or(word);
        let verb = words
            .next()
            .filter(|_| VERBS.contains(&program))
            .filter(|verb| !verb.starts_with('-'));
        return Some(match verb {
            Some(verb) => format!("{program} {verb}"),
            None => program.to_owned(),
        });
    }
}

fn path_glob(path: &str) -> Option<String> {
    let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
    if name.is_empty() {
        return None;
    }
    let name = match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => format!("*.{extension}"),
        _ => name.to_owned(),
    };
    Some(if folder.is_empty() {
        name
    } else {
        format!("{folder}/{name}")
    })
}

#[cfg(test)]
#[path = "rows_tests.rs"]
mod tests;
