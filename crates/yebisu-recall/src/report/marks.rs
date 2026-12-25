//! What the lines of a terminal say about its work: commits, pull requests,
//! results of tests and builds, commands and instructions.
//!
//! A line is untrusted and may show anything, a source file full of test
//! summaries included. So only whole, well-formed lines count, and what a
//! helper reported into its supervisor's window counts for neither.

use super::{
    closing,
    command::{Command, Commits},
    fold::{self, Fold},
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
    /// The agent asked for a decision.
    Asked,
}

impl What {
    /// Thousands of these say no more than the last of them.
    fn is_plenty(&self) -> bool {
        matches!(
            self,
            Self::Run(_) | Self::Failed(_) | Self::Folded(_) | Self::Command(_) | Self::Asked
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

pub(super) fn read(lines: &[Line], writer: Writer<'_>) -> Vec<Mark> {
    let mut reader = Reader {
        writer,
        marks: Vec::new(),
        now: None,
        prose: None,
        package: false,
        commits: Vec::new(),
    };
    let mut skip_to = 0;
    for at in 0..lines.len() {
        if at >= skip_to {
            skip_to = reader.line(lines, at);
        }
    }
    reader.marks
}

struct Reader<'a> {
    writer: Writer<'a>,
    marks: Vec<Mark>,
    /// The command whose output the next rows are, as far as anyone can see.
    now: Option<Arc<Command>>,
    /// What the agent is saying, as far as it was read. Words are no results:
    /// `the regression came in with 1a2b3c4` made no commit.
    prose: Option<String>,
    /// go's last line is a bare FAIL after the lines of the packages.
    package: bool,
    /// Commands of the group that is still open which commit, and whose answer
    /// nobody saw.
    commits: Vec<(Place, String, Commits)>,
}

impl Reader<'_> {
    /// Reads one line and returns the next that is to be read.
    fn line(&mut self, lines: &[Line], at: usize) -> usize {
        let line = &lines[at];
        let next = at + 1;
        let agent = self.writer.agent;
        let row = words::main_column(&line.text);
        let (bullet, text) = words::bullet(row);
        if text.is_empty() {
            return next;
        }
        if let Some(note) = text.strip_prefix("<hc")
            && note.starts_with([' ', '>'])
        {
            let whole = note_text(&lines[at..]);
            if let Some(task) = from_parent(&whole, self.writer.parent) {
                self.push(line, text, What::Instruction(clipped(&task)));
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
            self.now = Some(Arc::clone(&command));
            self.prose = None;
            if !self.is_old(line) {
                if let Some(commits) = &command.commits
                    && self.commits.len() < MAX_GROUP
                {
                    let quote = text.trim_start_matches("Bash(").to_owned();
                    self.commits.push((line.place, quote, commits.clone()));
                }
                self.push(line, text, What::Command(command));
            }
            return next;
        }
        if agent && bullet == Some(Bullet::Prompt) {
            self.now = None;
            self.prose = None;
            if is_instruction(text) {
                self.push(line, text, What::Instruction(clipped(text)));
            }
            return next;
        }
        // What stood there before the night is nobody's work of the night.
        if self.is_old(line) {
            return next;
        }
        if agent && let Some((fold, whole)) = fold::at(&lines[at..]) {
            self.now = None;
            self.prose = None;
            self.folded(line, &whole, fold);
            return next;
        }
        if agent {
            match bullet {
                // Once the agent speaks again, the output has ended.
                Some(Bullet::Message) => {
                    self.now = None;
                    self.prose = Some(String::new());
                }
                Some(_) => self.prose = None,
                None => {}
            }
        }
        if self.prose.is_some() {
            self.words(lines, at, text);
        } else if !self.now.as_ref().is_some_and(|now| now.shows_only) {
            self.output(lines, at, text);
        }
        next
    }

    /// The end of a group of commands, whose output is gone from the screen.
    fn folded(&mut self, line: &Line, whole: &str, fold: Fold) {
        let pending = std::mem::take(&mut self.commits);
        let (quiet, loud): (Vec<_>, Vec<_>) =
            pending.into_iter().partition(|(.., commits)| commits.quiet);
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
            self.push(line, whole, what);
        }
        for (number, merged) in &fold.requests {
            let what = What::PullRequest {
                url: format!("#{number}"),
                merged: *merged,
            };
            self.push(line, whole, what);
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
                self.push(line, &quote, what);
                if let Some(mark) = self.marks.last_mut() {
                    mark.shown = Some(shown);
                }
            }
        }
        self.push(line, whole, What::Folded(fold));
    }

    /// A row of what an agent says.
    fn words(&mut self, lines: &[Line], at: usize, text: &str) {
        let Some(mut prose) = self.prose.take() else {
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
        } else if words::sentences(&prose)
            .last()
            .is_some_and(closing::asks_for_a_decision)
        {
            self.push(&lines[at], text, What::Asked);
        }
        // Only the sentence that is going on matters.
        if prose.len() > MAX_PROSE {
            prose.clear();
        }
        self.prose = Some(prose);
    }

    /// A row that a program printed.
    fn output(&mut self, lines: &[Line], at: usize, text: &str) {
        let line = &lines[at];
        let now = self.now.clone();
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
                summary.last = text == "FAIL" && self.package;
                self.package = text != "FAIL" && !text.starts_with("--- ");
            }
            self.push(line, text, What::Run(summary));
        } else if let Some((id, subject)) = commit(text) {
            // A log that a test prints can look like git's own words.
            if now
                .as_ref()
                .is_none_or(|now| !now.known || now.commits.is_some())
            {
                self.commits.pop();
                let amends = match &now {
                    Some(now) => now.commits.as_ref().is_some_and(|one| one.amends),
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
            thin(&mut self.marks);
        }
        self.marks.push(Mark {
            place: line.place,
            until: line.until,
            quote: words::quote(quote),
            shown: None,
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

/// Whether a person, or a supervisor, typed this to give a task.
fn is_instruction(text: &str) -> bool {
    let choice = words::leading_number(text).is_some_and(|_| {
        text.trim_start_matches(|c: char| c.is_ascii_digit())
            .starts_with(['.', ')'])
    });
    !(choice
        || text.starts_with(['/', '!', '#'])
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
