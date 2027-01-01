//! What the lines of a terminal say about its work: commits, pull requests,
//! results of tests and builds, commands and instructions.
//!
//! A line is untrusted and may show anything, a source file full of test
//! summaries included. So only whole, well-formed lines count, and what a
//! helper reported into its supervisor's window counts for neither.

use super::{
    By, asking, closing,
    command::{Command, Commits},
    fold::{self, Fold},
    glance,
    runs::{self, Summary},
    scope::Detail,
    words::{self, Bullet},
};
use crate::{
    extract::Line,
    model::{Moment, Place},
};
use std::sync::Arc;

/// Rows of a note that is looked for its end.
const NOTE_ROWS: usize = 60;
/// Rows a program broke one line into that are read as one.
const JOINED_ROWS: usize = 6;
/// Columns that a program may leave free at the right.
const EDGE: usize = 6;
/// Marks kept of one terminal; beyond it the oldest go.
const MAX_MARKS: usize = 40_000;
/// Bytes of a message that are kept to find the sentence a row belongs to.
const MAX_PROSE: usize = 2_000;
/// Commands that a program folds into one line.
const MAX_GROUP: usize = 64;
/// Characters of an instruction.
const MAX_WORDS: usize = 400;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Mark {
    pub place: Place,
    /// How long the line stood: it may have been unfinished at `place`.
    pub until: Moment,
    pub quote: String,
    /// Where the quote stands, when that is an earlier place.
    pub shown: Option<Place>,
    /// Who says it, when no screen shows the quote.
    pub by: By,
    pub what: What,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum What {
    Commit {
        /// Empty when nothing showed it.
        id: String,
        /// Empty when nobody can tell which of several commits this was.
        subject: String,
        /// It took the place of the commit before it.
        amends: bool,
    },
    PullRequest {
        /// Its address, gh's `owner/project#12`, or `#12` alone.
        url: String,
        merged: bool,
    },
    Run(Summary),
    /// The name of something that a run says has failed.
    Failed(Detail),
    /// `Ran 3 shell commands · 1 failed`: their output is folded away.
    Folded(Fold),
    /// An agent, or a person at a shell, started this command.
    Command(Arc<Command>),
    Instruction(String),
    /// The terminal's core told an agent about one of its helpers, or a helper
    /// wrote: `t12 photo-hash exited (exit 2)`. What follows is the same task.
    Notice(String),
    /// A command to the agent's program itself, such as `/compact`: no task.
    Service,
    /// The agent asked for a decision.
    Asked,
    /// The first sentence of a message of the agent, which may leave the screen
    /// before the message ends.
    Opening,
}

impl What {
    /// Thousands of these say no more than the last of them.
    fn is_plenty(&self) -> bool {
        matches!(
            self,
            Self::Run(_)
                | Self::Failed(_)
                | Self::Folded(_)
                | Self::Command(_)
                | Self::Asked
                | Self::Opening
        )
    }
}

/// Who writes into the terminal decides how a line is read.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Writer<'a> {
    /// A coding agent: `❯` is what a person typed, not a shell's prompt.
    pub agent: bool,
    /// The address of the terminal that started this one.
    pub parent: Option<&'a str>,
    /// Columns of the terminal; 0 when nobody knows.
    pub cols: u16,
    /// Where it was started; commands are read relative to it.
    pub cwd: &'a str,
    /// What was drawn up to here is older than the night: the recorder's first
    /// attach brings the history of the day with it.
    pub old: Option<Place>,
}

/// Rows before one that its meaning can depend on, and rows behind it, itself
/// included.
const BEFORE: usize = 3;
const BEHIND: usize = NOTE_ROWS + 1;
/// Lines that are kept while they are read.
const KEPT: usize = 4096;
/// Lines come in the order in which they left the screen. Most do within this
/// time; the states of a row that counts come together up to ten minutes late.
const LATE_MS: u64 = 75_000;

/// Finds the marks in the lines of one terminal, in the order of their places.
pub(super) struct Marker<'a> {
    reader: Reader<'a>,
    lines: Vec<Line>,
    /// The next line to read.
    at: usize,
}

impl<'a> Marker<'a> {
    pub fn new(writer: Writer<'a>) -> Self {
        Self {
            reader: Reader {
                writer,
                marks: Vec::new(),
                grouped: 0,
                commits: Vec::new(),
                context: Context::default(),
                apart: None,
            },
            lines: Vec::new(),
            at: 0,
        }
    }

    pub fn take(&mut self, line: Line) {
        self.lines.push(line);
        if self.lines.len() >= KEPT {
            self.read(BEHIND);
            let gone = self.at.saturating_sub(BEFORE).min(self.lines.len());
            self.lines.drain(..gone);
            self.at -= gone;
        }
    }

    /// What was typed by the agent's record: whole, where a screen has its first rows.
    pub fn typed(&self, text: &str, place: Place) -> Option<Mark> {
        let text = pasted(text);
        let what = typed(text, self.reader.writer.parent)?;
        Some(Mark {
            place,
            until: place.at,
            quote: words::quote(text),
            shown: None,
            by: By::Record,
            what,
        })
    }

    /// A command by the record, with the results of tests and builds in its last
    /// rows. It began at `start`, and `end` is where it was over.
    pub fn ran(
        &mut self,
        text: &str,
        start: Place,
        (end, until): (Place, Moment),
        output: &[String],
    ) -> Vec<Mark> {
        let command = Arc::new(Command::read(text, self.reader.writer.cwd));
        let lines = output.iter().map(|row| Line {
            place: end,
            until: end.at,
            text: row.clone(),
            joins_next: false,
        });
        let lines: Vec<Line> = lines.collect();
        self.reader.context = Context {
            now: Some(Arc::clone(&command)),
            ..Context::default()
        };
        self.reader.marks.clear();
        self.reader.grouped = 0;
        for at in (0..lines.len()).filter(|_| !command.shows_only) {
            let (_, text) = words::bullet(words::main_column(&lines[at].text));
            self.reader.output(&lines, at, text);
        }
        let results = std::mem::take(&mut self.reader.marks).into_iter();
        // What it committed and opened the record says by itself.
        let results = results.filter(|mark| matches!(mark.what, What::Run(_) | What::Failed(_)));
        let command = Mark {
            place: end,
            until,
            quote: words::quote(text),
            shown: Some(start),
            by: By::Record,
            what: What::Command(command),
        };
        let results = results.map(|mark| Mark {
            by: By::Record,
            ..mark
        });
        std::iter::once(command).chain(results).collect()
    }

    pub fn finish(mut self) -> Vec<Mark> {
        self.read(1);
        self.reader.group(usize::MAX);
        let mut marks = self.reader.marks;
        marks.sort_by_key(|mark| (mark.place.at, mark.place.seq));
        marks
    }

    /// Reads every line that as many follow as `behind` says, itself included.
    fn read(&mut self, behind: usize) {
        while self.at + behind <= self.lines.len() {
            self.at = self.reader.line(&self.lines, self.at);
        }
    }
}

#[cfg(test)]
fn read(lines: &[Line], writer: Writer<'_>) -> Vec<Mark> {
    let mut marker = Marker::new(writer);
    lines.iter().cloned().for_each(|line| marker.take(line));
    marker.finish()
}

struct Reader<'a> {
    writer: Writer<'a>,
    /// Sorted only up to `grouped`, which says how many went through `group`.
    marks: Vec<Mark>,
    grouped: usize,
    /// Commits of the group of commands that is still open, whose answer nobody
    /// saw: where, in which command, and what it says about them.
    commits: Vec<(Place, String, Commits)>,
    context: Context,
    /// The context that goes on when the rows that came late are over.
    apart: Option<Context>,
}

/// What the rows before say about the next one.
#[derive(Default)]
struct Context {
    /// The newest row that said anything.
    at: Moment,
    /// The command whose output the next rows are, as far as anyone can see.
    now: Option<Arc<Command>>,
    /// What the agent is saying, as far as it was read. Words are no results:
    /// `the regression came in with 1a2b3c4` made no commit.
    prose: Option<String>,
    /// go's last line is a bare FAIL after the lines of the packages.
    package: bool,
}

impl Reader<'_> {
    /// Reads one line and returns the next that is to be read.
    fn line(&mut self, lines: &[Line], at: usize) -> usize {
        let line = &lines[at];
        let next = at + 1;
        let agent = self.writer.agent;
        if at == 0 || !lines[at - 1].joins_next {
            self.begin(&lines[at..]);
        }
        let row = words::main_column(&line.text);
        let (bullet, text) = words::bullet(row);
        if text.is_empty() {
            return next;
        }
        if let Some(note) = text.strip_prefix("<hc")
            && note.starts_with([' ', '>'])
        {
            let whole = note_text(&lines[at..]);
            let what = typed(words::bullet(&whole).1, self.writer.parent);
            if let Some(what) = what.filter(|what| agent || !matches!(what, What::Notice(_))) {
                self.push(line, text, what);
            }
            return if note.contains("</hc>") {
                next
            } else {
                note_end(lines, at)
            };
        }
        if let Some(shown) = command(row, agent) {
            let whole = command_text(shown, bullet, &lines[at..], self.writer.cols);
            let command = Arc::new(Command::read(&whole, self.writer.cwd));
            self.says(line, Some(Arc::clone(&command)), None);
            if !self.is_old(line) {
                self.push(line, text, What::Command(command));
            }
            return next;
        }
        if agent && bullet == Some(Bullet::Prompt) {
            self.says(line, None, None);
            if let Some(what) = typed(text, self.writer.parent) {
                self.push(line, text, what);
            }
            return next;
        }
        // What stood there before the night is nobody's work of the night.
        if self.is_old(line) {
            return next;
        }
        if agent && let Some((fold, whole)) = fold::at(&lines[at..]) {
            self.says(line, None, None);
            self.push(line, &whole, What::Folded(fold));
            return next;
        }
        if agent {
            match bullet {
                // Once the agent speaks again, the output has ended.
                Some(Bullet::Message) => {
                    self.says(line, None, Some(String::new()));
                    let below = lines.get(next).filter(|_| line.joins_next);
                    if !glance::is_call(row, below.map(|line| line.text.as_str())) {
                        let whole = opening(&lines[at..], self.writer.cols);
                        // `Copying the build to the server` describes a command.
                        let ends = ['.', '!', '?', '。', '！', '？', ')', '）'];
                        if whole.ends_with(ends) {
                            self.push(line, &whole, What::Opening);
                        }
                    }
                }
                Some(_) => self.context.prose = None,
                None => {}
            }
        }
        let now = self.context.now.as_ref();
        if self.context.prose.is_some() {
            self.words(lines, at, text);
        } else if !now.is_some_and(|now| now.shows_only) {
            self.output(lines, at, text);
        }
        next
    }

    /// Rows that stood below one another begin. When all of them are much older
    /// than the last words, they are read by themselves, and then those go on.
    fn begin(&mut self, lines: &[Line]) {
        if let Some(context) = self.apart.take() {
            self.context = context;
        }
        let lines = &lines[..lines.len().min(BEHIND)];
        let run = 1 + lines.iter().take_while(|line| line.joins_next).count();
        let run = lines.iter().take(run);
        let newest = run.map(|line| line.place.at).max();
        if newest.is_some_and(|newest| self.context.at.since(newest) > LATE_MS) {
            self.apart = Some(std::mem::take(&mut self.context));
        }
    }

    /// Whose words the next rows are.
    fn says(&mut self, line: &Line, now: Option<Arc<Command>>, prose: Option<String>) {
        let context = &mut self.context;
        context.at = context.at.max(line.place.at);
        (context.now, context.prose) = (now, prose);
    }

    /// Puts the marks in order and adds what the first `to` of them say together:
    /// the end of a group of commands tells that they succeeded, but not always
    /// what they made. A command often leaves the screen's text after that line.
    fn group(&mut self, to: usize) {
        self.marks[self.grouped..].sort_by_key(|mark| (mark.place.at, mark.place.seq));
        let rest = self
            .marks
            .split_off(to.clamp(self.grouped, self.marks.len()));
        for mark in self.marks.split_off(self.grouped) {
            match &mark.what {
                What::Command(command) if !command.commits.is_empty() => {
                    let quote = mark.quote.trim_start_matches("Bash(").to_owned();
                    // A row can come twice, once beside each of its neighbours.
                    let known = self.commits.iter();
                    let is_new = !known
                        .rev()
                        .any(|(at, known, _)| (*at, known) == (mark.place, &quote));
                    let room = MAX_GROUP.saturating_sub(self.commits.len());
                    for made in command.commits.iter().take(room).filter(|_| is_new) {
                        self.commits.push((mark.place, quote.clone(), made.clone()));
                    }
                }
                // Git itself said what it made.
                What::Commit { .. } => drop(self.commits.pop()),
                What::Folded(fold) => self.folded(&mark, fold),
                _ => {}
            }
            self.marks.push(mark);
        }
        self.grouped = self.marks.len();
        self.marks.extend(rest);
    }

    /// The end of a group of commands, whose output is gone from the screen.
    fn folded(&mut self, mark: &Mark, fold: &Fold) {
        let pending = std::mem::take(&mut self.commits).into_iter();
        let (quiet, loud): (Vec<_>, Vec<_>) = pending.partition(|(.., commits)| commits.quiet);
        let mut push = |quote: &str, shown: Option<Place>, what: What| {
            self.marks.push(Mark {
                place: mark.place,
                until: mark.until,
                quote: words::quote(quote),
                shown,
                by: By::Screen,
                what,
            });
        };
        // A commit that failed is not named, and then nobody can tell which
        // message belongs to which id.
        let each = loud.len() == fold.commits.len();
        for (at, (id, amends)) in fold.commits.iter().enumerate() {
            let made = loud.get(at).filter(|_| each);
            let what = What::Commit {
                id: id.clone(),
                subject: made.map_or_else(String::new, |(.., made)| made.subject.clone()),
                amends: *amends,
            };
            push(&mark.quote, None, what);
        }
        for (number, merged) in &fold.requests {
            let what = What::PullRequest {
                url: format!("#{number}"),
                merged: *merged,
            };
            push(&mark.quote, None, what);
        }
        // All of them succeeded, so what was to be committed is.
        let unnamed = if fold.commits.is_empty() {
            loud
        } else {
            Vec::new()
        };
        for (shown, quote, commits) in unnamed.into_iter().chain(quiet) {
            if fold.failed == 0 && commits.proven {
                let what = What::Commit {
                    id: String::new(),
                    subject: commits.subject,
                    amends: commits.amends,
                };
                push(&quote, Some(shown), what);
            }
        }
    }

    /// A row of what an agent says.
    fn words(&mut self, lines: &[Line], at: usize, text: &str) {
        let Some(mut prose) = self.context.prose.take() else {
            return;
        };
        words::join(&mut prose, text);
        if text.contains("https://")
            && let Some(url) = pull_request(&address(&lines[at..], self.writer.cols))
            && words::sentences(&prose)
                .find(|sentence| sentence.contains("https://"))
                .is_some_and(closing::opens)
        {
            let quote = url.clone();
            self.push(&lines[at], &quote, What::PullRequest { url, merged: false });
            prose.clear();
        } else if let Some(asked) = words::sentences(&prose)
            .last()
            .filter(|one| asking::asks_for_a_decision(one))
        {
            self.push(&lines[at], asked, What::Asked);
        }
        // Only the sentence that is going on matters.
        if prose.len() > MAX_PROSE {
            prose.clear();
        }
        self.context.prose = Some(prose);
    }

    /// A row that a program printed.
    fn output(&mut self, lines: &[Line], at: usize, text: &str) {
        let line = &lines[at];
        let now = self.context.now.clone();
        let detail = runs::detail(text);
        let (before, after) = match detail {
            Some(target @ Detail::Target(_)) => (None, Some(target)),
            other => (other, None),
        };
        if let Some(name) = before {
            self.push(line, text, What::Failed(name));
        }
        if let Some(mut summary) = runs::summary(text) {
            if summary.tool == "go" {
                summary.last = text == "FAIL" && self.context.package;
                self.context.package = text != "FAIL" && !text.starts_with("--- ");
            }
            self.push(line, text, What::Run(summary));
        } else if let Some((id, subject)) = commit(text) {
            // A log that a test prints can look like git's own words.
            if now
                .as_ref()
                .is_none_or(|now| !now.known || !now.commits.is_empty())
            {
                let amends = match &now {
                    Some(now) => now.commits.iter().any(|one| one.amends),
                    // Without an agent the command stands in the rows above.
                    None => lines[at.saturating_sub(3)..at]
                        .iter()
                        .any(|line| line.text.contains("--amend")),
                };
                let what = What::Commit {
                    id,
                    subject,
                    amends,
                };
                self.push(line, text, what);
            }
        } else if text.contains("https://") {
            let whole = address(&lines[at..], self.writer.cols);
            let opened = match &now {
                Some(now) if now.opens => true,
                Some(now) if now.known => false,
                // `gh pr create` prints nothing but the address.
                _ => !words::bullet(whole.trim()).1.contains(' ') || closing::opens(text),
            };
            if opened && let Some(url) = pull_request(&whole) {
                let quote = url.clone();
                self.push(line, &quote, What::PullRequest { url, merged: false });
            }
        } else if let Some(url) = merged(text) {
            self.push(line, text, What::PullRequest { url, merged: true });
        }
        if let Some(target) = after {
            self.push(line, text, What::Failed(target));
        }
    }

    fn is_old(&self, line: &Line) -> bool {
        self.writer.old.is_some_and(|old| line.place <= old)
    }

    fn push(&mut self, line: &Line, quote: &str, what: What) {
        if self.marks.len() >= MAX_MARKS {
            self.group(MAX_MARKS / 2);
            let rest = self.marks.len() - self.grouped;
            thin(&mut self.marks);
            self.grouped = self.marks.len().saturating_sub(rest);
        }
        self.marks.push(Mark {
            place: line.place,
            until: line.until,
            quote: words::quote(quote),
            shown: None,
            by: By::Screen,
            what,
        });
    }
}

/// Makes room in the older half. Results and commands go first, for later ones
/// say more; commits and pull requests are counted, so they stay while they can.
fn thin(marks: &mut Vec<Mark>) {
    let half = marks.len() / 2;
    let mut at = 0;
    marks.retain(|mark| {
        at += 1;
        at > half || !mark.what.is_plenty()
    });
    if marks.len() > MAX_MARKS / 4 * 3 {
        marks.drain(..MAX_MARKS / 2);
    }
}

/// What a person, a supervisor or the core typed into an agent.
fn typed(text: &str, parent: Option<&str>) -> Option<What> {
    let note = text.strip_prefix("<hc");
    if let Some(note) = note.filter(|note| note.starts_with([' ', '>'])) {
        let task = from_parent(note, parent).map(|task| What::Instruction(clipped(&task)));
        return task.or_else(|| notice(note).map(What::Notice));
    }
    if is_service(text) {
        return Some(What::Service);
    }
    is_instruction(text).then(|| What::Instruction(clipped(text)))
}

/// What was pasted, out of the element in which Claude Code records it.
fn pasted(text: &str) -> &str {
    let text = text.trim();
    let Some(inner) = text.strip_prefix("<pasted_content") else {
        return text;
    };
    let inner = inner.split_once('>').map_or(inner, |(_, inner)| inner);
    inner.trim_end_matches("</pasted_content>").trim()
}

fn clipped(text: &str) -> String {
    words::clip(text, MAX_WORDS).to_owned()
}

/// A command with the rows below it, when the program broke it over several.
fn command_text(shown: &str, bullet: Option<Bullet>, lines: &[Line], cols: u16) -> String {
    let mut whole = shown.to_owned();
    // `Bash(` tells by its parenthesis where the command ends.
    let closes = bullet == Some(Bullet::Message) && lines[0].text.contains("Bash(");
    let ends = |text: &str| closes && text.trim_end().ends_with(')');
    if ends(&lines[0].text) {
        return whole;
    }
    for pair in lines.windows(2).take(JOINED_ROWS) {
        let row = words::main_column(&pair[0].text);
        let below = words::main_column(&pair[1].text);
        let (bullet, text) = words::bullet(below);
        let broken = words::wrapped(row, below, usize::from(cols));
        if !pair[0].joins_next || bullet.is_some() || !(closes || cols > 0 && broken) {
            break;
        }
        whole.push(if broken { ' ' } else { '\n' });
        if ends(text) {
            whole.push_str(text.trim_end().trim_end_matches(')'));
            break;
        }
        whole.push_str(text);
    }
    whole
}

/// A row and, when an address runs to its right edge, the rows on which the
/// program went on with it. Rows that merely stand below each other are not
/// joined: `pull/1` above `2 files changed` is not pull request 12.
fn address(lines: &[Line], cols: u16) -> String {
    let mut whole = String::new();
    for line in lines.iter().take(JOINED_ROWS) {
        let row = words::main_column(&line.text);
        whole.push_str(if whole.is_empty() { row } else { row.trim() });
        let edge = usize::from(cols).saturating_sub(EDGE);
        let runs_on = whole
            .rfind("https://")
            .is_some_and(|at| !whole[at..].contains(char::is_whitespace));
        if !(line.joins_next && runs_on && row.chars().count() >= edge) {
            break;
        }
    }
    whole
}

/// The first sentence of a message, over as many rows as it takes.
fn opening(lines: &[Line], cols: u16) -> String {
    let mut whole = String::new();
    let mut before = "";
    for line in lines.iter().take(JOINED_ROWS) {
        let row = words::main_column(&line.text);
        let (bullet, text) = words::bullet(row);
        let goes_on = bullet.is_none() && !words::is_item(text);
        if !before.is_empty() && !(goes_on && words::wrapped(before, text, usize::from(cols))) {
            break;
        }
        words::join(&mut whole, text);
        before = row;
        if !line.joins_next || words::sentences(&whole).count() > 1 {
            break;
        }
    }
    let mut sentences = words::sentences(&whole);
    let first = sentences.next().unwrap_or_default();
    // `Done.` is no news.
    let next = sentences.next().filter(|_| first.chars().count() < 12);
    next.unwrap_or(first).to_owned()
}

/// A note with the rows below it, up to its end.
fn note_text(lines: &[Line]) -> String {
    let mut whole = String::new();
    for line in lines.iter().take(JOINED_ROWS) {
        words::join(&mut whole, words::main_column(&line.text));
        if whole.contains("</hc>") || !line.joins_next {
            break;
        }
    }
    whole
}

fn note_end(lines: &[Line], from: usize) -> usize {
    lines
        .iter()
        .enumerate()
        .skip(from + 1)
        .take(NOTE_ROWS)
        .find(|(_, line)| line.text.contains("</hc>"))
        .map_or(from + 1, |(at, _)| at + 1)
}

/// `<hc from="t3 lead" reach="...">Review x.rs</hc>`, when `t3` started us.
fn from_parent(note: &str, parent: Option<&str>) -> Option<String> {
    let parent = parent?;
    let from = note.split_once("from=\"")?.1;
    let (sender, rest) = from.split_once('"')?;
    if sender.split(' ').next() != Some(parent) {
        return None;
    }
    let body = rest.split_once('>')?.1;
    let body = body.split("</hc>").next().unwrap_or(body).trim();
    (!body.is_empty()).then(|| body.to_owned())
}

/// A command that an agent shows before running it.
fn command(row: &str, agent: bool) -> Option<&str> {
    if !agent {
        return None;
    }
    match words::bullet(row) {
        // Claude Code: `⎿  $ cargo test`, and earlier `⏺ Bash(cargo test)`.
        (Some(Bullet::Answer), text) => text.strip_prefix("$ "),
        // Codex: `• Ran cargo test`. Claude Code writes `● Running the tests`,
        // which describes a command in the words of the agent.
        (Some(Bullet::Message), text) if words::is_codex(row) => text
            .strip_prefix("Ran ")
            .or_else(|| text.strip_prefix("Running "))
            .filter(|command| !command.ends_with(['.', '…'])),
        (Some(Bullet::Message), text) => text
            .strip_prefix("Bash(")
            .map(|rest| rest.strip_suffix(')').unwrap_or(rest)),
        _ => None,
    }
}

/// What agents write into their empty input line themselves.
const PLACEHOLDERS: [&str; 14] = [
    "Try \"",
    "Try “",
    "Ask Codex",
    "Explain this codebase",
    "Summarize recent commits",
    "Implement {",
    "Find and fix a bug in @",
    "Write tests for @",
    "Improve documentation in @",
    "Run /review on",
    "Use /skills",
    "Press up to edit",
    "Once fixed, send a message",
    "Type a message",
];

/// `<hc>t12 photo-hash exited (exit 2). Last lines: ...`: the first sentence.
/// A note without a sender is the core's.
fn notice(note: &str) -> Option<String> {
    let (head, body) = note.split_once('>')?;
    let body = body.split("</hc>").next().unwrap_or(body).trim();
    let told = match head.split_once("from=\"") {
        Some((_, sender)) => format!("a note from {}", sender.split('"').next()?),
        None => words::sentences(body)
            .next()?
            .trim_end_matches(['.', ':'])
            .to_owned(),
    };
    Some(words::quote(&told))
}

/// What stands in an input line for text that was pasted into it. The text
/// itself follows in the transcript.
fn is_pasted(text: &str) -> bool {
    let inner = text
        .strip_prefix('[')
        .and_then(|rest| rest.trim_end().strip_suffix(']'));
    inner.is_some_and(|inner| {
        !inner.contains(['[', ']'])
            && (inner.starts_with("Pasted text #")
                || inner.starts_with("Image #")
                || inner.starts_with("Pasted Content "))
    })
}

/// Commands that Claude Code and Codex answer themselves. Any other, such as
/// `/review`, is a task like one in words.
fn is_service(text: &str) -> bool {
    let Some(name) = text.strip_prefix('/') else {
        return false;
    };
    let name = name.split(' ').next().unwrap_or_default();
    matches!(
        name,
        "add-dir"
            | "agents"
            | "approvals"
            | "bashes"
            | "clear"
            | "compact"
            | "config"
            | "context"
            | "cost"
            | "diff"
            | "doctor"
            | "effort"
            | "exit"
            | "export"
            | "fast"
            | "help"
            | "hooks"
            | "ide"
            | "login"
            | "logout"
            | "mcp"
            | "memory"
            | "model"
            | "new"
            | "permissions"
            | "plugin"
            | "quit"
            | "rename"
            | "resume"
            | "rewind"
            | "skills"
            | "stats"
            | "status"
            | "statusline"
            | "tasks"
            | "terminal-setup"
            | "theme"
            | "todos"
            | "undo"
            | "usage"
            | "vim"
    )
}

/// Whether a person, or a supervisor, typed this to give a task.
fn is_instruction(text: &str) -> bool {
    let choice = words::leading_number(text).is_some_and(|_| {
        text.trim_start_matches(|c: char| c.is_ascii_digit())
            .starts_with(['.', ')'])
    });
    !(choice
        || text.starts_with(['!', '#'])
        || is_service(text)
        || is_pasted(text)
        || PLACEHOLDERS.iter().any(|start| text.starts_with(start))
        || text.chars().count() < 3
        || matches!(text, "Yes" | "No" | "yes" | "no" | "continue" | "go on"))
}

/// `[main 1a2b3c4] Fix the parser`, as git prints a commit it made.
fn commit(text: &str) -> Option<(String, String)> {
    let (head, subject) = text.strip_prefix('[')?.split_once("] ")?;
    let (branch, id) = head.rsplit_once(' ')?;
    let is_id = (7..=40).contains(&id.len())
        && id
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase());
    // `[INFO 1234567]` is a log; a branch, or `(root-commit)`, is one word.
    let branch_like =
        branch == "detached HEAD" || !branch.trim_end_matches(" (root-commit)").contains(' ');
    let subject = subject.trim();
    (is_id && branch_like && !branch.is_empty() && !subject.is_empty())
        .then(|| (id.to_owned(), words::quote(subject)))
}

/// The address of a pull request (GitHub) or a merge request (GitLab).
pub(super) fn pull_request(text: &str) -> Option<String> {
    let mut rest = text;
    while let Some(at) = rest.find("https://") {
        let url = &rest[at..];
        let end = url
            .find(|c: char| {
                c.is_whitespace()
                    || matches!(c, ')' | ']' | '>' | '"' | '\'' | '`' | '」' | '）' | '。')
            })
            .unwrap_or(url.len());
        let url = &url[..end];
        for middle in ["/pull/", "/merge_requests/"] {
            if let Some((repository, number)) = url.split_once(middle)
                && words::leading_number(number).is_some()
                && repository.matches('/').count() >= 4
                && repository.chars().all(|c| c.is_ascii_graphic())
            {
                let digits = number.len()
                    - number
                        .trim_start_matches(|c: char| c.is_ascii_digit())
                        .len();
                return Some(url[..repository.len() + middle.len() + digits].to_owned());
            }
        }
        rest = &rest[at + end.max(1)..];
    }
    None
}

/// `✓ Squashed and merged pull request #12 (title)`, as gh prints it.
fn merged(text: &str) -> Option<String> {
    let rest = text.strip_prefix(['✓', '✔'])?.trim_start();
    let lower = rest.to_ascii_lowercase();
    let at = lower.find("merged pull request ")?;
    let named = rest[at..].split_whitespace().nth(3)?;
    let (_, number) = named.rsplit_once('#')?;
    number.parse::<u32>().ok().map(|_| named.to_owned())
}

/// A commit that a sentence names.
pub(super) fn named_commit(sentence: &str) -> Option<&str> {
    sentence
        .split(|c: char| !c.is_ascii_alphanumeric())
        .find(|word| {
            (7..=40).contains(&word.len())
                && word
                    .chars()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
                && word.chars().any(|c| c.is_ascii_digit())
                && word.chars().any(|c| c.is_ascii_alphabetic())
        })
}

#[cfg(test)]
#[path = "marks_tests.rs"]
mod tests;
