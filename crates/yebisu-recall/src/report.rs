//! One night in one minute, for a reader who has seen nothing: what finished,
//! what failed, what waits for a decision, when nobody supervised, and what
//! was not recorded. Every statement opens the moment that shows it.
//!
//! [`night`] reads events and text from a [`Source`] and returns a
//! [`Report`]. Facts are data, not prose, so each client words them in its own
//! language; the program's own words travel as quotes. How one row is made:
//!
//! 1. `history` reads the events of a terminal once and keeps the few facts;
//! 2. `marks` reads its lines for commits, pull requests and test results,
//!    with `command` for what a command line runs and `runs` for what the
//!    tools print;
//! 3. `tasks` cuts the terminal into tasks: turns, programs under a shell;
//!    `tally` keeps the results of each, and `scope` tells which run makes
//!    which failure good;
//! 4. `glance` reads the screen a task ended on, as a person would, and
//!    `closing` the last words of its agent;
//! 5. `verdict` decides the outcome and picks the statements;
//! 6. `check` looks every quote up on the replayed screen and drops what is
//!    not there;
//! 7. `fit` keeps the whole small.

mod asking;
mod check;
mod claims;
mod closing;
mod command;
mod digest;
mod family;
mod fit;
mod fold;
mod glance;
mod history;
mod join;
mod lanes;
mod marks;
mod naming;
mod night;
pub mod plain;
pub mod repository;
mod runs;
mod scope;
pub mod session;
mod source;
mod supervision;
mod tally;
mod tasks;
mod told;
mod verdict;
mod words;

pub use check::check;
pub use repository::{Commit, Repositories, Repository, Unread, Why};
pub use source::{Known, Source, Standing};

use crate::{
    Result,
    model::{GapCause, Moment, Place, TerminalUid},
};
use serde::{Deserialize, Serialize};
use std::ops::{Deref, DerefMut};

/// Grows when a reader of the older shape would misunderstand a report.
pub const VERSION: u32 = 1;

/// The night between two moments, ready to be shown.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Report {
    pub version: u32,
    pub from: Moment,
    pub to: Moment,
    pub counts: Counts,
    /// What needs the reader first comes first.
    pub rows: Vec<Row>,
    /// Every terminal of the night, supervisors before their helpers.
    pub lanes: Vec<Lane>,
    /// Stretches that were not recorded, or may not be complete.
    pub missing: Vec<Missing>,
    pub supervisors: Vec<Supervisor>,
    /// Rows left out because their evidence did not replay.
    pub dropped: u32,
    /// Rows left out because the report would have been too long. They are in
    /// the counts.
    pub omitted: u32,
}

/// What was known from beside the recordings, and waits that are over: lists that an
/// older client does not read.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Beside {
    /// What was made in the folders of the night, by Git itself.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub repositories: Vec<Repository>,
    /// Folders about which Git could not be asked: commits in them are only those
    /// that a screen or a record showed.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unread: Vec<Unread>,
    /// How many more there are because the owner excluded them. Their names are not told.
    #[serde(skip_serializing_if = "none")]
    pub excluded: u32,
    /// Waits for a person that were answered, in the order of their beginning.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub answered: Vec<Answered>,
    /// The session records that were read, and whose they are.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub records: Vec<Joined>,
    /// Entries left out of the lists beside the rows, for the report would have been too long.
    #[serde(skip_serializing_if = "none")]
    pub omitted_beside: u32,
}

/// A report with everything that a host tells. As JSON it is one object.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FullReport {
    #[serde(flatten)]
    pub report: Report,
    #[serde(flatten)]
    pub beside: Beside,
}

impl Deref for FullReport {
    type Target = Report;

    fn deref(&self) -> &Report {
        &self.report
    }
}

impl DerefMut for FullReport {
    fn deref_mut(&mut self) -> &mut Report {
        &mut self.report
    }
}

/// The headline. Tasks are counted once, by outcome; `unwatched` counts
/// stretches, not tasks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Counts {
    pub terminals: u32,
    pub unwatched: u32,
    pub waits: u32,
    pub failed: u32,
    pub stopped: u32,
    pub ended: u32,
    pub finished: u32,
    pub working: u32,
    /// At work when their recording stopped; not among `working`.
    pub unknown: u32,
    pub commits: u32,
    pub pull_requests: u32,
    /// Commands that are not listed: steps of an agent's work in a terminal of
    /// their own, and short ones under a shell that showed no result.
    pub unlisted: u32,
}

/// How a task stands, in the order the reader needs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// A supervisor showed nothing while its helpers worked.
    Unwatched,
    /// It cannot go on without a person.
    Waits,
    Failed,
    /// It ended before it was done.
    Stopped,
    /// A command under a shell is over, and nothing says how it went: a
    /// shell's prompt tells no exit code.
    Ended,
    Finished,
    Working,
    /// Written by a newer version.
    #[serde(other)]
    Other,
}

/// One task, or one stretch without supervision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    pub outcome: Outcome,
    pub uid: TerminalUid,
    pub task: String,
    pub named_by: NamedBy,
    /// The terminal's name, or its address.
    pub terminal: String,
    /// The agent that did the work, or the command that was run.
    #[serde(default)]
    pub program: String,
    /// The terminal that started this one, when it was recorded too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub under: Option<TerminalUid>,
    pub from: Moment,
    /// When the outcome came about: since then it waits, or is over. While it
    /// is at work, the last moment that is recorded.
    pub until: Moment,
    /// `until` is only when it was first seen: it may have come about as early
    /// as this, for nothing in between was recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub not_before: Option<Moment>,
    /// Nothing was recorded from here on, so it may have changed since: an
    /// answer given, or work that is over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unknown_since: Option<Moment>,
    /// All of them; the statements name only the newest.
    #[serde(default, skip_serializing_if = "none")]
    pub commits: u32,
    #[serde(default, skip_serializing_if = "none")]
    pub pull_requests: u32,
    /// The first one is the reason for the outcome.
    pub facts: Vec<Statement>,
}

fn yes() -> bool {
    true
}

fn is_yes(whole: &bool) -> bool {
    *whole
}

fn none(count: &u32) -> bool {
    *count == 0
}

/// Where a task's name is from, the best source first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NamedBy {
    /// The program's status, or the title it gave its window.
    Title,
    Terminal,
    Label,
    /// What it was asked to do.
    Instruction,
    /// The command line.
    Command,
    /// The last part of the working directory.
    Directory,
    #[serde(other)]
    Other,
}

/// A fact and the moment that shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Statement {
    pub fact: Fact,
    pub evidence: Evidence,
}

/// The moment of a recording to open, and what proves the statement there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Evidence {
    pub place: Place,
    /// Words that are on the screen at `place`, always. With [`By::Screen`]
    /// they prove the fact; otherwise they only show what there was to see,
    /// and may be empty.
    pub quote: String,
    #[serde(default, skip_serializing_if = "By::is_screen")]
    pub by: By,
}

/// What proves a statement. Exit codes and a program's reports about itself are
/// recorded, but no screen shows them; the agent's own record and Git are beside
/// the recording, and the place is the moment at which it came about.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum By {
    /// The quote says it.
    #[default]
    Screen,
    /// The program reported it (OSC 7501).
    Status,
    /// The system saw the program run or end.
    Program,
    /// Nothing was drawn.
    Silence,
    /// The agent's own record of its session has it.
    Record,
    /// Git has it.
    Git,
    #[serde(other)]
    Other,
}

impl By {
    fn is_screen(&self) -> bool {
        *self == Self::Screen
    }
}

/// What happened, for a client to put into words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum Fact {
    /// The supervisor showed nothing from `from` to `to` while `helpers`
    /// worked. `back` is false when it has shown nothing since.
    Unwatched {
        from: Moment,
        to: Moment,
        back: bool,
        why: Silence,
        /// Its own message at the time.
        said: String,
        helpers: Vec<String>,
    },
    /// The program reported that it needs a person: `permission`,
    /// `question`, `auth`, or no kind. `said` is its message.
    Blocked {
        kind: Option<String>,
        said: String,
    },
    /// A dialog or a prompt on the screen has no answer.
    Asks {
        question: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        choices: Vec<String>,
    },
    /// The program reported an error, in its words.
    Error {
        said: String,
    },
    /// A usage limit, a rate limit or an empty balance stopped it.
    Limit {
        said: String,
    },
    Exited {
        code: i32,
    },
    /// Its program ended with this code before its turn was over: a person
    /// closed it.
    Closed {
        code: i32,
    },
    /// `reason` is the core's word: `killed`, `server_stop`, `host_shutdown`.
    Ended {
        signal: Option<i32>,
        reason: String,
    },
    /// A person stopped the turn.
    Interrupted,
    /// The last result of a test run; `suites` summaries were added up. One
    /// that passed with 0 tests ran none.
    Tests {
        tool: String,
        ok: bool,
        passed: Option<u32>,
        failed: Option<u32>,
        suites: u32,
    },
    Build {
        tool: String,
        ok: bool,
        errors: Option<u32>,
    },
    /// The run above was started again, and its result was not on the screen.
    RanAgain {
        command: String,
    },
    /// `id` is empty when no screen showed it, and `subject` when nobody can
    /// tell which of several messages it had.
    Commit {
        id: String,
        subject: String,
    },
    /// `url` is its address, or what was shown in place of it: gh's
    /// `owner/project#12`, or the `#12` that Claude Code leaves.
    PullRequest {
        url: String,
        merged: bool,
    },
    /// The program's closing words.
    Said {
        text: String,
    },
    /// Its closing words say that the work is not done.
    SaidNotDone {
        text: String,
    },
    /// The program reported that it is done.
    Done,
    /// It went idle, and nothing shows a result.
    Idle,
    /// The shell's prompt came back; no exit code is recorded there.
    Returned,
    /// Still at work; `doing` is its own message.
    Working {
        doing: String,
        progress: Option<u8>,
    },
    /// Still at work, but the screen has not changed since `since`; not
    /// `whole` when a part of that time was not recorded.
    Silent {
        since: Moment,
        #[serde(default = "yes", skip_serializing_if = "is_yes")]
        whole: bool,
    },
    #[serde(other)]
    Other,
}

/// Why a supervisor showed nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Silence {
    /// It waited for a person.
    Waited,
    /// It reported an error, or hit a limit.
    Failed,
    /// It had finished its own turn.
    Idle,
    /// It said it was working and showed nothing.
    Hung,
    /// Its program had ended.
    Ended,
    /// It never said.
    #[serde(other)]
    Unknown,
}

/// One terminal over the night.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lane {
    pub uid: TerminalUid,
    pub terminal: String,
    #[serde(default)]
    pub host: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub under: Option<TerminalUid>,
    /// In order and without holes, from the terminal's first moment.
    pub spans: Vec<Span>,
}

/// A stretch in one state; as JSON `[state, from, to]`, for there are many.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span(pub State, pub Moment, pub Moment);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Working,
    Waits,
    Idle,
    Failed,
    Ended,
    /// Not recorded.
    Gap,
    #[serde(other)]
    Other,
}

/// Output that was not recorded, or may not have been.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Missing {
    pub cause: GapCause,
    pub from: Moment,
    pub to: Moment,
    /// How many stretches this stands for, and their length in milliseconds;
    /// that of the longest where terminals began just before they were recorded.
    pub stretches: u32,
    pub ms: u64,
    /// Lines known to be lost; `None` when nobody can tell.
    pub lines: Option<u64>,
    /// The terminals concerned; empty for the whole host.
    pub uids: Vec<TerminalUid>,
}

impl Missing {
    /// Whether it stands for terminals that were recorded less than a second after
    /// they began: all of the night share one line.
    pub fn is_late_start(&self) -> bool {
        self.cause == GapCause::BeforeRecording && self.ms < night::LATE_MS
    }
}

/// A wait for a person that ended with an answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answered {
    pub uid: TerminalUid,
    pub from: Moment,
    pub to: Moment,
    /// As in [`Fact::Blocked`].
    pub kind: Option<String>,
    pub said: String,
    pub evidence: Evidence,
}

/// A session record, and the terminal that showed the same.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Joined {
    /// The record's own, by which its text is found.
    pub record: TerminalUid,
    /// The directory it began in.
    pub folder: String,
    pub from: Moment,
    pub to: Moment,
    /// `None` when no recorded terminal showed what it says.
    pub uid: Option<TerminalUid>,
    /// The terminal was started with the id of this session, or showed it.
    pub by_id: bool,
    /// How many of its sentences the terminal showed at their time, of how many.
    pub shown: u32,
    pub of: u32,
}

/// A terminal that started others, and how their tasks stand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Supervisor {
    pub uid: TerminalUid,
    pub terminal: String,
    /// The oldest of them; `counts.terminals` counts them all.
    pub helpers: Vec<TerminalUid>,
    /// Of the helpers' tasks, not its own.
    pub counts: Counts,
    /// The last moment it showed anything.
    pub last_shown: Option<Moment>,
}

/// Reads the night between two moments. `to` is now, or the moment the reader
/// asks about; there is no clock in here.
pub fn full(source: &mut impl Source, from: Moment, to: Moment) -> Result<FullReport> {
    night::night(source, from, to)
}

/// The same without what stands beside the rows.
pub fn night(source: &mut impl Source, from: Moment, to: Moment) -> Result<Report> {
    full(source, from, to).map(|full| full.report)
}

impl Report {
    /// Several hosts' reports of the same night as one.
    pub fn joined(reports: impl IntoIterator<Item = Self>) -> Self {
        let mut all = Self {
            version: VERSION,
            ..Self::default()
        };
        for (at, report) in reports.into_iter().enumerate() {
            all.version = all.version.max(report.version);
            all.from = if at == 0 {
                report.from
            } else {
                all.from.min(report.from)
            };
            all.to = all.to.max(report.to);
            all.counts.add(&report.counts);
            all.rows.extend(report.rows);
            all.lanes.extend(report.lanes);
            all.missing.extend(report.missing);
            all.supervisors.extend(report.supervisors);
            all.dropped = all.dropped.saturating_add(report.dropped);
            all.omitted = all.omitted.saturating_add(report.omitted);
        }
        // Stable: each host's own order holds inside an outcome.
        all.rows.sort_by_key(|row| (row.outcome, row.is_unknown()));
        all
    }
}

impl Beside {
    /// Takes in what another host tells.
    pub fn join(&mut self, other: Self) {
        self.repositories.extend(other.repositories);
        self.unread.extend(other.unread);
        self.excluded = self.excluded.saturating_add(other.excluded);
        self.answered.extend(other.answered);
        self.records.extend(other.records);
        self.omitted_beside = self.omitted_beside.saturating_add(other.omitted_beside);
    }

    /// Takes out the terminals that do not stay. What Git tells is not from a terminal and stays, without the name of one.
    pub fn leave_out(&mut self, stays: impl Fn(&TerminalUid) -> bool) {
        self.answered.retain(|one| stays(&one.uid));
        self.records
            .retain(|one| one.uid.as_ref().is_none_or(&stays));
        for one in &mut self.repositories {
            one.terminals.retain(&stays);
            for commit in &mut one.commits {
                commit.by = commit.by.filter(&stays);
            }
        }
    }
}

impl Counts {
    fn add(&mut self, other: &Self) {
        for (mine, theirs) in [
            (&mut self.terminals, other.terminals),
            (&mut self.unwatched, other.unwatched),
            (&mut self.waits, other.waits),
            (&mut self.failed, other.failed),
            (&mut self.stopped, other.stopped),
            (&mut self.ended, other.ended),
            (&mut self.finished, other.finished),
            (&mut self.working, other.working),
            (&mut self.unknown, other.unknown),
            (&mut self.commits, other.commits),
            (&mut self.pull_requests, other.pull_requests),
            (&mut self.unlisted, other.unlisted),
        ] {
            *mine = mine.saturating_add(theirs);
        }
    }

    fn row(&mut self, row: &Row) {
        let slot = self.slot(row);
        *slot = slot.saturating_add(1);
        self.commits = self.commits.saturating_add(row.commits);
        self.pull_requests = self.pull_requests.saturating_add(row.pull_requests);
    }

    /// The count that a row belongs to.
    fn slot(&mut self, row: &Row) -> &mut u32 {
        match row.outcome {
            Outcome::Unwatched => &mut self.unwatched,
            Outcome::Waits => &mut self.waits,
            Outcome::Failed => &mut self.failed,
            Outcome::Stopped | Outcome::Other => &mut self.stopped,
            Outcome::Ended => &mut self.ended,
            Outcome::Finished => &mut self.finished,
            Outcome::Working if row.is_unknown() => &mut self.unknown,
            Outcome::Working => &mut self.working,
        }
    }
}

impl Row {
    /// It was at work when its recording stopped; how it stands is not known.
    pub fn is_unknown(&self) -> bool {
        self.outcome == Outcome::Working && self.unknown_since.is_some()
    }
}

#[cfg(test)]
#[path = "report_tests.rs"]
mod tests;
