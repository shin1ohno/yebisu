//! One screen, read as a person reads it: is there a question, did something
//! go wrong, what did the program say last. Layouts are those of Claude Code
//! 2.1 and Codex, plus the prompts of ordinary programs. What the words of an
//! agent mean is decided in `closing`.

use super::{
    asking::{self, Question},
    closing::{self, Admission},
    digest::{self, Digest},
    fold, runs,
    words::{self, Bullet, bare, bullet, choice, is_item, is_question, is_rule, split_column},
};
use unicode_width::UnicodeWidthStr;

/// Rows above the end in which a dialog or an error is looked for.
const NEAR: usize = 24;
/// Columns that agents leave free before their words.
const TEXT_INDENT: usize = 2;
/// Rows of closing words that are read.
const CLOSING_ROWS: usize = 200;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Glance {
    pub asks: Option<Ask>,
    /// The agent's last message, paragraph by paragraph.
    pub closing: Vec<String>,
    /// Its first rows have left the screen.
    pub headless: bool,
    /// A limit or an API error below the last message.
    pub trouble: Option<Trouble>,
    pub interrupted: Option<String>,
    /// A spinner turns: the agent is at work.
    pub busy: bool,
    /// The last row that says something.
    pub last: Option<String>,
    /// A row near the end that names an error.
    pub error: Option<String>,
    /// The row above it that says why, where that one only counts or sums up.
    pub cause: Option<String>,
    /// The last words of a program are an error of its own.
    pub failed: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Ask {
    pub question: String,
    pub choices: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Trouble {
    pub said: String,
    pub limit: bool,
}

impl Glance {
    /// `cols` is the width of the screen, 0 when nobody knows.
    pub fn of(screen: &[String], cols: u16) -> Self {
        let (rows, cols) = columns(screen, cols);
        Self::read(&rows, cols)
    }

    /// A screen on which the next task was already typed: only what stands
    /// above it belongs to the task before.
    pub fn before_next(screen: &[String], cols: u16) -> Self {
        let (rows, cols) = columns(screen, cols);
        let typed = rows.iter().rposition(|row| {
            let (kind, text) = bullet(row);
            kind == Some(Bullet::Prompt) && !text.is_empty() && !is_choice(text)
        });
        Self::read(&rows[..typed.unwrap_or(rows.len())], cols)
    }

    /// The screen of an agent that was given one task on its command line: all
    /// it prints is its last message, in rows that only the terminal breaks.
    pub fn of_batch(screen: &[String], cols: u16) -> Self {
        let rows: Vec<&str> = screen.iter().map(String::as_str).collect();
        let mut glance = Self::read(&rows, usize::from(cols));
        if glance.closing.is_empty() {
            glance.closing = printed(written(&rows), usize::from(cols));
        }
        glance
    }

    fn read(rows: &[&str], cols: usize) -> Self {
        let rows = written(rows);
        let input = input_box(rows);
        let body = written(&rows[..input.unwrap_or(rows.len())]);
        // An empty input line below means that no dialog is open.
        let asks = if input.is_none() { ask(rows) } else { None };
        let (closing, below, headless) = closing(body, cols);
        let (error, cause) = error(body);
        Self {
            closing,
            headless,
            trouble: trouble(&body[below..], cols),
            interrupted: find(&body[below..], is_interrupted),
            busy: busy(rows),
            last: last(body),
            error,
            cause,
            failed: failed(body),
            asks,
        }
    }

    /// The questions that the closing words leave open, the main one first.
    pub fn questions(&self) -> Vec<Question> {
        asking::questions(&self.closing)
    }

    /// The closing words that admit that the work is not done.
    pub fn not_done(&self) -> Option<(Admission, &str)> {
        closing::not_done(&self.closing)
    }

    /// The closing words in a few sentences, without `known`, which are quoted
    /// already. `tests` tells that a run on the screen speaks for the tests.
    pub fn said(&self, known: &[&str], tests: bool) -> Digest {
        digest::digest(&self.closing, known, tests, self.headless)
    }
}

/// The rows without frames and panels, and the width they had.
fn columns(screen: &[String], cols: u16) -> (Vec<&str>, usize) {
    let mut width = usize::from(cols);
    let rows = screen
        .iter()
        .map(|row| {
            let (row, panel) = split_column(row);
            if let Some(panel) = panel {
                width = width.min(panel);
            }
            row
        })
        .collect();
    (rows, width)
}

/// The rows down to the last one with text. An agent may keep its input line at
/// the bottom of a tall window and leave the middle blank.
fn written<'a, 'b>(rows: &'a [&'b str]) -> &'a [&'b str] {
    let end = rows
        .iter()
        .rposition(|row| !row.trim().is_empty())
        .map_or(0, |at| at + 1);
    &rows[..end]
}

/// Where an agent's empty or half-typed input line begins, if it is there.
fn input_box(rows: &[&str]) -> Option<usize> {
    let from = rows.len().saturating_sub(NEAR);
    let mut prompts = (from..rows.len())
        .rev()
        .filter(|at| bullet(rows[*at]).0 == Some(Bullet::Prompt));
    // Claude Code draws it between two lines, whatever stands in it.
    let framed = |at: &usize| {
        *at > 0 && is_rule(rows[at - 1]) && rows.get(at + 1).is_none_or(|row| is_rule(row))
    };
    if let Some(at) = prompts.clone().find(framed) {
        return Some(at - 1);
    }
    // Codex leaves a blank row and an indented footer below. A shell's prompt
    // has none, and below an instruction stands what the agent did with it.
    let at = prompts.next()?;
    let footer = |row: &&str| row.trim().is_empty() || row.starts_with("  ");
    let codex = rows[at].trim_start().starts_with('›')
        && !is_choice(bullet(rows[at]).1)
        && rows.get(at + 1).is_none_or(|row| row.trim().is_empty())
        && rows.len() - at <= 4
        && rows[at + 1..].iter().all(footer);
    codex.then_some(at)
}

/// `1. Yes`, one choice of a dialog.
fn is_choice(text: &str) -> bool {
    choice(text).is_some()
}

/// The open question on a screen without an input line.
fn ask(rows: &[&str]) -> Option<Ask> {
    numbered(rows)
        .or_else(|| hinted(rows))
        .or_else(|| prompt(rows))
}

/// Numbered choices of which one is marked, near the end of the screen.
fn numbered(rows: &[&str]) -> Option<Ask> {
    let from = rows.len().saturating_sub(NEAR);
    let marked = (from..rows.len()).rev().find(|at| {
        let (kind, text) = bullet(rows[*at]);
        kind == Some(Bullet::Prompt) && is_choice(text)
    })?;
    let first = (from..=marked)
        .rev()
        .find(|at| choice(bare(rows[*at])).is_some_and(|(number, _)| number == 1))?;
    let mut choices: Vec<String> = Vec::new();
    for row in &rows[first..] {
        if let Some((number, label)) = choice(bare(row))
            && number as usize == choices.len() + 1
        {
            choices.push(words::name(label));
        }
    }
    // What the dialog offers besides the answers.
    let own = ["Type something", "Chat about this", "Other"];
    while choices.len() > 2
        && choices
            .last()
            .is_some_and(|last| own.iter().any(|own| last.trim_end_matches('.') == *own))
    {
        choices.pop();
    }
    // One numbered line with a mark is a list, not a choice.
    if choices.len() < 2 {
        return None;
    }
    Some(Ask {
        question: question_above(rows, first)?,
        choices,
    })
}

/// Choices without numbers, known by the hint below them.
fn hinted(rows: &[&str]) -> Option<Ask> {
    let from = rows.len().saturating_sub(6);
    rows[from..].iter().find(|row| {
        let lower = row.to_lowercase();
        [
            "esc to cancel",
            "enter to confirm",
            "enter to select",
            "enter to submit",
        ]
        .iter()
        .any(|hint| lower.contains(hint))
    })?;
    let near = rows.len().saturating_sub(NEAR);
    let marked = (near..rows.len())
        .rev()
        .find(|at| bullet(rows[*at]).0 == Some(Bullet::Prompt))?;
    let question = question_above(rows, marked)?;
    let choices = rows[marked.saturating_sub(4)..]
        .iter()
        .map(|row| bare(row))
        .skip_while(|text| words::squeeze(text) == words::squeeze(&question) || text.is_empty())
        .take_while(|text| !text.is_empty())
        .filter(|text| !is_question(text))
        .map(words::name)
        .collect();
    Some(Ask { question, choices })
}

/// The nearest question above `at`; without one, the nearest text.
fn question_above(rows: &[&str], at: usize) -> Option<String> {
    let above = || {
        rows[..at]
            .iter()
            .rev()
            .take(10)
            .map(|row| bare(row))
            .filter(|text| !text.is_empty() && !is_rule(text))
    };
    above()
        .find(|text| is_question(text))
        .or_else(|| above().next())
        .map(words::quote)
}

/// A program that stopped at a question on its last row.
fn prompt(rows: &[&str]) -> Option<Ask> {
    let row = rows.last()?.trim();
    let lower = row.to_lowercase();
    let end = lower.trim_end_matches([':', '?', ' ', '›', '>', '…']);
    let choices = [
        "[y/n]",
        "(y/n)",
        "[yes/no]",
        "(yes/no)",
        "(yes/no/[fingerprint])",
        "(y)",
        "[y/n/q]",
        "[y,n,q,a,d,e,?]",
        "[y,n,q,a,d,s,e,p,?]",
        "[y,n,q,a,d,k,j,g,/,e,p,?]",
    ];
    let secret = (lower.starts_with("password")
        || lower.starts_with("[sudo] password")
        || lower.starts_with("enter passphrase")
        || lower.starts_with("username for '")
        || lower.starts_with("password for '"))
        && row.ends_with(':');
    let key = lower.starts_with("press enter to continue")
        || lower.starts_with("press any key")
        || lower.starts_with("press return to continue");
    let asked = choices.iter().any(|choice| end.ends_with(choice.trim_end_matches('?')))
        // inquirer: `? Pick a package manager ›`
        || (row.starts_with("? ") && row.chars().count() > 3);
    (asked || secret || key).then(|| Ask {
        question: words::quote(row),
        choices: Vec::new(),
    })
}

/// The last message of an agent, the row below it, and whether its first rows
/// are missing. Without a message the whole body is below.
fn closing(body: &[&str], cols: usize) -> (Vec<String>, usize, bool) {
    let mut start = None;
    for at in (0..body.len()).rev().take(CLOSING_ROWS) {
        let (kind, text) = bullet(body[at]);
        match kind {
            Some(Bullet::Message) if is_call(body[at], body.get(at + 1).copied()) => {
                return (Vec::new(), at, false);
            }
            Some(Bullet::Message) => {
                start = Some(at);
                break;
            }
            // Whatever an answer says, it is not the agent's message.
            Some(Bullet::Answer) => return (Vec::new(), at, false),
            Some(Bullet::Prompt) if !text.is_empty() => return (Vec::new(), at + 1, false),
            None if fold::read(text).is_some() => return (Vec::new(), at + 1, false),
            _ => {}
        }
    }
    // The message is indented below its mark; a footer or an error is not.
    let marked = start.map(|at| (at, body[at].len() - body[at].trim_start().len() + 1));
    let headless = marked.is_none();
    let Some((start, least)) = marked.or_else(|| Some((without_start(body)?, TEXT_INDENT))) else {
        return (Vec::new(), 0, false);
    };
    let mut paragraphs = vec![String::new()];
    let mut end = start;
    let mut before = "";
    // The column of the list item that is being read.
    let mut item = None;
    for (at, row) in body.iter().enumerate().skip(start) {
        let indent = row.len() - row.trim_start().len();
        let text = if at == start {
            bullet(row).1
        } else {
            row.trim()
        };
        if text.is_empty() {
            paragraphs.push(String::new());
            item = None;
            continue;
        }
        if at > start && (indent < least || is_rule(text)) {
            break;
        }
        end = at + 1;
        // An item goes on only further to the right than it began.
        let new = is_item(text) || item.is_some_and(|column| indent <= column);
        if new {
            item = is_item(text).then_some(indent);
        }
        match paragraphs.last_mut() {
            Some(paragraph) if paragraph.is_empty() => words::join(paragraph, text),
            // Two rows of one sentence, or two that only stand together.
            Some(paragraph) if !new && words::wrapped(before, text, cols) => {
                words::join_broken(paragraph, before, text, cols);
            }
            _ => paragraphs.push(text.to_owned()),
        }
        before = row;
    }
    paragraphs.retain(|paragraph| !paragraph.is_empty());
    (paragraphs, end, headless)
}

/// The paragraphs of a text that was printed as it is: every line is one.
fn printed(rows: &[&str], cols: usize) -> Vec<String> {
    let mut paragraphs: Vec<String> = Vec::new();
    let mut width = 0;
    let from = rows.len().saturating_sub(CLOSING_ROWS);
    for row in &rows[from..] {
        let text = row.trim_end();
        match paragraphs.last_mut() {
            Some(paragraph) if cols > 0 && width + 1 >= cols => {
                // A blank at the edge is not in the row that it ends.
                if text.starts_with(' ') || width < cols && text.is_ascii() {
                    paragraph.push(' ');
                }
                paragraph.push_str(text.trim_start());
            }
            _ => paragraphs.push(text.trim_start().to_owned()),
        }
        width = text.width();
    }
    paragraphs.retain(|paragraph| !paragraph.is_empty());
    paragraphs
}

/// Where a message begins whose first rows have left the screen: agents indent
/// what they say, so everything down to the end is indented or blank.
fn without_start(body: &[&str]) -> Option<usize> {
    let indented =
        |row: &&str| row.trim().is_empty() || row.len() - row.trim_start().len() >= TEXT_INDENT;
    let footer = |row: &&str| bullet(row).0 == Some(Bullet::Spinner);
    let end = body
        .iter()
        .rposition(|row| !footer(row) && !row.trim().is_empty())?;
    let from = body[..=end]
        .iter()
        .rposition(|row| !indented(row))
        .map_or(0, |at| at + 1);
    // One indented row alone is any program's output.
    (end - from.min(end) >= 3).then_some(from)
}

/// Whether a marked row is a tool at work rather than words.
pub(super) fn is_call(row: &str, next: Option<&str>) -> bool {
    let (_, text) = bullet(row);
    let word = text.split(' ').next().unwrap_or_default();
    let named = text.split_once('(').is_some_and(|(name, _)| {
        !name.is_empty()
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ':' | '.'))
    });
    // Claude Code writes `● Running the tests · 2s`, but its closing words may
    // begin like that as well.
    let sentence = !words::is_codex(row) && text.ends_with(['.', '?', '!', '。', '？', '！']);
    named
        || !sentence
            && matches!(
                word,
                "Ran"
                    | "Running"
                    | "Explored"
                    | "Exploring"
                    | "Edited"
                    | "Waited"
                    | "Called"
                    | "Working"
            )
        || next.is_some_and(|row| bullet(row).0 == Some(Bullet::Answer))
}

/// How agents say that a limit stopped them.
const LIMITS: [&str; 11] = [
    "you've hit your",
    "you've reached your",
    "usage limit reached",
    "session limit reached",
    "hour limit reached",
    "weekly limit reached",
    "hit your usage limit",
    "credit balance is too low",
    "credit balance too low",
    "out of usage credits",
    "insufficient_quota",
];
/// Words that mean a limit only where an error is reported: a server that says
/// how many requests it allows is well.
const LIMIT_ERRORS: [&str; 5] = [
    "rate limit",
    "rate_limit",
    "quota exceeded",
    "too many requests",
    "usage limit",
];

/// Whether the message of an error is about a limit.
pub(super) fn is_limit(text: &str) -> bool {
    let lower = text.to_lowercase().replace('’', "'");
    LIMITS
        .iter()
        .chain(&LIMIT_ERRORS)
        .any(|limit| lower.contains(limit))
}

/// What stopped an agent, in the rows below its last message. Only rows that
/// begin like such a notice count: what a tool prints about limits does not.
fn trouble(below: &[&str], cols: usize) -> Option<Trouble> {
    let from = below.len().saturating_sub(NEAR);
    let mut found = None;
    for (at, row) in below.iter().enumerate().skip(from) {
        let text = bare(row).trim_start_matches(['∷', '⚠', '■', '✗', '✘', ' ']);
        let start = text.split(['.', '·']).next().unwrap_or_default();
        let start = start.to_lowercase().replace('’', "'");
        let error = text.starts_with("API Error")
            || text.starts_with("stream error")
            || text.contains("stream disconnected before completion");
        let notice = LIMITS.iter().any(|limit| start.contains(limit))
            && !start.contains(['"', '`'])
            && start.split(' ').count() <= 12;
        if error || notice {
            let mut said = text.to_owned();
            // The rest of a sentence that the program broke.
            let mut before = *row;
            for next in below.iter().skip(at + 1).take(2) {
                let ends = next.trim().is_empty() || is_rule(next) || bullet(next).0.is_some();
                if ends || !words::wrapped(before, next, cols) {
                    break;
                }
                words::join(&mut said, next);
                before = next;
            }
            found = Some(Trouble {
                limit: notice || is_limit(&said),
                said: words::quote(&said),
            });
        }
    }
    found
}

/// `∷ Interrupted · What should Claude do instead?`. The sign in front changes
/// from version to version.
fn is_interrupted(text: &str) -> bool {
    let text = text.trim_start_matches(|c: char| !c.is_alphanumeric());
    let rest = text.strip_prefix("Interrupted");
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '·', '.']))
        || text.contains("Conversation interrupted")
        || text.starts_with("Request interrupted by user")
}

fn find(rows: &[&str], wanted: impl Fn(&str) -> bool) -> Option<String> {
    rows.iter()
        .rev()
        .take(NEAR)
        .map(|row| bare(row))
        .find(|text| wanted(text))
        .map(words::quote)
}

fn busy(rows: &[&str]) -> bool {
    rows.iter().rev().take(NEAR).any(|row| {
        let (kind, text) = bullet(row);
        text.contains("esc to interrupt")
            || (kind == Some(Bullet::Spinner)
                && text
                    .split(' ')
                    .next()
                    .is_some_and(|word| word.ends_with('…')))
    })
}

/// The rows of a shell's `time` below the one that says how long it took.
fn is_cpu_time(text: &str) -> bool {
    let mut words = text.split_whitespace();
    matches!(words.next(), Some("user" | "sys"))
        && words
            .next()
            .is_some_and(|time| time.ends_with('s') && time.contains('m'))
        && words.next().is_none()
}

/// Hints, footers and lines that no one reads as output.
fn is_chrome(text: &str) -> bool {
    text.is_empty()
        || is_cpu_time(text)
        || is_rule(text)
        || text.starts_with("? for shortcuts")
        || text.starts_with("⏵⏵")
        || text.starts_with('⏸')
        || text.starts_with('◐')
        || text.contains("ctrl+o to expand")
        || text.contains("esc to interrupt")
        || text.contains("context left")
        || text.contains("esc to cancel")
}

fn last(body: &[&str]) -> Option<String> {
    let said = |row: &&&str| {
        let (kind, text) = bullet(row);
        !(is_chrome(text)
            || is_prompt(text)
            || kind == Some(Bullet::Spinner) && text.contains(" for "))
    };
    body.iter()
        .rev()
        .find(said)
        .map(|row| words::quote(bare(row)))
}

/// Whether a row begins as programs begin their errors.
fn begins_an_error(text: &str) -> bool {
    let lower = text.to_lowercase();
    // `RuntimeError: ...` says more than the `Traceback` above it.
    let word = lower.split(' ').next().unwrap_or_default();
    ["error:", "exception:", "fatal:", "panic:"]
        .iter()
        .any(|end| word.ends_with(end))
        || word.starts_with("error[")
        || lower.contains(" panicked at ")
}

/// What systems and programs say when something does not work.
const TROUBLES: [&str; 35] = [
    "error",
    "failed",
    "failure",
    "not found",
    "no such file",
    "denied",
    "cannot ",
    "can't ",
    "could not ",
    "couldn't ",
    "unable to ",
    "killed",
    "no space left",
    "disk full",
    "quota exceeded",
    "read-only file system",
    "too many open files",
    "out of memory",
    "timed out",
    "timeout",
    "refused",
    "unreachable",
    "reset by peer",
    "broken pipe",
    "not permitted",
    "already in use",
    "unauthorized",
    "forbidden",
    "expired",
    "aborted",
    "segmentation fault",
    "失敗",
    "エラー",
    "できません",
    "見つかりません",
];

/// Rows above a sum of failures in which their cause is looked for.
const ABOVE: usize = 4;

/// The row that explains a failure: the last that begins like an error, with
/// the last that mentions one as second best. Programs often end on a sum such
/// as `backup failed: 1 of 7 folders incomplete`; then the row above it that
/// says why comes as well.
fn error(body: &[&str]) -> (Option<String>, Option<String>) {
    let near = || {
        body.iter()
            .rev()
            .take(NEAR)
            .map(|row| bare(row))
            .enumerate()
    };
    let mentions = |text: &str| {
        let lower = text.to_lowercase();
        let well = runs::summary(text).is_some_and(|summary| summary.ok)
            || ["0 errors", "0 failed", "no error", "0 failures"]
                .iter()
                .any(|words| lower.contains(words));
        !well && TROUBLES.iter().any(|word| lower.contains(word))
    };
    let found = near()
        .find(|(_, text)| begins_an_error(text))
        .or_else(|| near().find(|(_, text)| mentions(text)));
    let Some((at, text)) = found else {
        return (None, None);
    };
    if begins_an_error(text) {
        return (Some(words::quote(text)), None);
    }
    let cause = near()
        .skip(at + 1)
        .take(ABOVE)
        .take_while(|(_, text)| !text.is_empty())
        .map(|(_, text)| text)
        .find(|above| mentions(above) && *above != text && runs::summary(above).is_none());
    (Some(words::quote(text)), cause.map(words::quote))
}

/// Rows after an error that still belong to it: `See the log for details.`
const AFTER_ERROR: usize = 2;

/// The error with which a program under a shell ended: nothing but a row or
/// two stands between it and the prompt that came back.
fn failed(body: &[&str]) -> Option<String> {
    body.iter()
        .rev()
        .map(|row| bare(row))
        .filter(|text| !text.is_empty() && !is_prompt(text))
        .take(1 + AFTER_ERROR)
        // Above a prompt with a command stands the output of another one.
        .take_while(|text| begins_an_error(text) || !holds_a_command(text))
        .find(|text| begins_an_error(text))
        .map(words::quote)
}

/// Rows by which a screen is found again in a later one.
const TAIL: usize = 3;

/// Whether a row came after the screen `before`. Prompts look like anything,
/// so an error may stand there from the command before this one.
pub(super) fn is_new(before: &[String], screen: &[String], said: &str) -> bool {
    let rows = |screen: &[String]| -> Vec<String> {
        let rows = screen.iter().map(|row| row.trim_end());
        rows.filter(|row| !row.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let (before, now) = (rows(before), rows(screen));
    // The last row may have gone on since, such as a prompt or a progress bar.
    let below = (0..2)
        .filter_map(|cut| before.get(..before.len().checked_sub(cut)?))
        .map(|before| &before[before.len().saturating_sub(TAIL)..])
        .filter(|tail| !tail.is_empty())
        .find_map(|tail| {
            let at = now.windows(tail.len()).rposition(|rows| rows == tail)?;
            Some(at + tail.len())
        })
        .unwrap_or(0);
    now[below..]
        .iter()
        .any(|row| words::quote(bare(row)) == said)
}

/// `night$`, `user@host ~ %`: a shell's prompt with nothing typed.
fn is_prompt(text: &str) -> bool {
    let before = text.trim_end_matches(['$', '%', '#', '❯']);
    // `Uploading 100%` is none.
    before.len() < text.len()
        && !before.ends_with(|c: char| c.is_ascii_digit())
        && text.chars().count() <= 80
}

/// `night$ make deploy`
fn holds_a_command(text: &str) -> bool {
    ["$ ", "% ", "# ", "❯ "].iter().any(|sign| {
        text.split_once(sign)
            .is_some_and(|(prompt, typed)| prompt.chars().count() <= 40 && !typed.trim().is_empty())
    })
}

#[cfg(test)]
#[path = "glance_tests.rs"]
mod tests;
