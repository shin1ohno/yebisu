//! The report as plain text, for a terminal and for tests. What needs the
//! reader comes first, and every line can be read alone.

mod beside;
mod headline;

use super::{
    Beside, By, Evidence, Fact, FullReport, NamedBy, Outcome, Report, Row, Silence, Statement,
    words,
};
use crate::model::{GapCause, Moment, TerminalUid};
use std::fmt::{self, Write};

const MINUTE_MS: u64 = 60_000;

/// What can be worded: a report, or one with what stands beside it.
#[derive(Debug, Clone, Copy)]
pub struct View<'a> {
    report: &'a Report,
    beside: &'a Beside,
}

/// A report that says nothing of what stands beside it.
static NOTHING: Beside = Beside {
    repositories: Vec::new(),
    unread: Vec::new(),
    excluded: 0,
    answered: Vec::new(),
    records: Vec::new(),
    omitted_beside: 0,
};

impl<'a> From<&'a Report> for View<'a> {
    fn from(report: &'a Report) -> Self {
        let beside = &NOTHING;
        Self { report, beside }
    }
}

impl<'a> From<&'a FullReport> for View<'a> {
    fn from(full: &'a FullReport) -> Self {
        let FullReport { report, beside } = full;
        Self { report, beside }
    }
}

/// Times are shown in the reader's zone, `offset` minutes east of UTC.
pub fn render<'a>(report: impl Into<View<'a>>, offset: i32) -> String {
    let View { report, beside } = report.into();
    let mut out = String::new();
    // Writing into a string cannot fail.
    let _ = Page {
        report,
        beside,
        offset,
    }
    .write(&mut out);
    // A report may come from a host that did not clean it.
    out.retain(|c| c == '\n' || !words::is_unsafe(c));
    out
}

/// What a statement says; terminals are named as in `report`.
pub fn fact(report: &Report, fact: &Fact, offset: i32) -> String {
    let View { report, beside } = report.into();
    let mut text = Page {
        report,
        beside,
        offset,
    }
    .fact(fact);
    text.retain(|c| !words::is_unsafe(c));
    text
}

struct Page<'a> {
    report: &'a Report,
    beside: &'a Beside,
    offset: i32,
}

impl Page<'_> {
    fn write(&self, out: &mut String) -> fmt::Result {
        self.headline(out)?;
        let mut before = None;
        for row in &self.report.rows {
            let group = heading(row);
            if before != Some(group) {
                before = Some(group);
                let order = match row.outcome {
                    Outcome::Waits => ", the longest first",
                    _ => "",
                };
                writeln!(out, "\n{group}{order}")?;
            }
            self.row(row, out)?;
        }
        if self.report.omitted > 0 {
            writeln!(
                out,
                "\n{} not shown: the report would be too long. The counts include them.",
                many(self.report.omitted, "more row")
            )?;
        }
        self.supervisors(out)?;
        self.repositories(out)?;
        self.missing(out)?;
        self.records(out)?;
        if self.beside.omitted_beside > 0 {
            writeln!(
                out,
                "\n{} of these lists not shown: the report would be too long.",
                many(self.beside.omitted_beside, "more line")
            )?;
        }
        if self.report.dropped > 0 {
            writeln!(
                out,
                "\n{} left out: the recording did not show their evidence.",
                many(self.report.dropped, "row")
            )?;
        }
        Ok(())
    }

    /// A task: whose it is, when, and what there is to say about it. A time or a
    /// quote is there only when it tells more than the words beside it.
    fn row(&self, row: &Row, out: &mut String) -> fmt::Result {
        write!(out, "* {}", row.terminal)?;
        if row.named_by != NamedBy::Terminal || row.task != row.terminal {
            write!(out, ": {}", row.task)?;
        }
        if !row.program.is_empty() && row.program != row.task && row.program != row.terminal {
            write!(out, " ({})", row.program)?;
        }
        if let Some(under) = row.under {
            write!(out, " under {}", self.name(under))?;
        }
        let until = match row.not_before {
            // Only the stretch without a recording is known.
            Some(earliest) => format!(
                "between {} and {}",
                self.clock(earliest),
                self.clock(row.until)
            ),
            None => self.clock(row.until),
        };
        match (row.outcome, row.unknown_since) {
            (Outcome::Waits, _) => write!(out, ", since {until}")?,
            (Outcome::Working, None) => write!(out, ", since {}", self.clock(row.from))?,
            _ => {
                write!(out, ", {} to {until}", self.clock(row.from))?;
                if row.not_before.is_none() {
                    write!(out, " ({})", length(row.until.since(row.from)))?;
                }
            }
        }
        if let Some(since) = row.unknown_since {
            write!(out, "; not recorded after {}", self.clock(since))?;
        }
        if row.commits > 0 {
            write!(out, ", {}", many(row.commits, "commit"))?;
        }
        writeln!(out)?;
        if let Some(later) = started_again(&self.report.rows, row) {
            writeln!(
                out,
                "    started again {}, see below",
                self.clock(later.from)
            )?;
        }
        let of = |wanted: fn(&Fact) -> bool| {
            let facts = row.facts.iter().enumerate();
            facts.filter(move |(_, one)| wanted(&one.fact))
        };
        let apart = |fact: &Fact| {
            matches!(
                fact,
                Fact::Said { .. } | Fact::Commit { .. } | Fact::Exited { .. } | Fact::Ended { .. }
            )
        };
        let speaks = of(|fact| matches!(fact, Fact::Said { .. }))
            .next()
            .is_some();
        for (at, statement) in row.facts.iter().enumerate() {
            // It is among what has finished, and its words say more.
            if speaks && statement.fact == (Fact::Exited { code: 0 }) {
                continue;
            }
            if at == 0 && !matches!(statement.fact, Fact::Said { .. } | Fact::Commit { .. })
                || !apart(&statement.fact)
            {
                self.statement(row, statement, out)?;
            }
        }
        if row.outcome == Outcome::Unwatched {
            for (_, statement) in of(|fact| matches!(fact, Fact::Said { .. })) {
                if let Fact::Said { text } = &statement.fact {
                    let text = text.trim_start_matches("<hc>");
                    let at = self.clock(statement.evidence.place.at);
                    writeln!(out, "    went on at {at}, when it was told: {text}")?;
                }
            }
            return Ok(());
        }
        // A word from long before the end is told with its time.
        let is_earlier = |one: &Statement| row.until.since(one.evidence.place.at) >= MINUTE_MS;
        let said: Vec<String> = of(|fact| matches!(fact, Fact::Said { .. }))
            .filter(|(_, one)| !is_earlier(one))
            .filter_map(|(_, one)| match &one.fact {
                Fact::Said { text } => Some(unmarked(text)),
                _ => None,
            })
            .collect();
        if !said.is_empty() {
            writeln!(out, "    said: {}", said.join(" · "))?;
        }
        for (_, one) in of(|fact| matches!(fact, Fact::Said { .. })) {
            if let Fact::Said { text } = &one.fact
                && is_earlier(one)
            {
                let at = self.clock(one.evidence.place.at);
                writeln!(out, "    said at {at}: {}", unmarked(text))?;
            }
        }
        self.answered(row, out)?;
        if !self.committed(row, out)? {
            // The newest is the first statement, and the list reads from the oldest.
            let mut commits: Vec<String> = of(|fact| matches!(fact, Fact::Commit { .. }))
                .filter_map(|(_, one)| commit(&one.fact))
                .collect();
            commits.reverse();
            if !commits.is_empty() {
                let more = match commits.len() < row.commits as usize {
                    true => "the last ones: ",
                    false => "",
                };
                writeln!(out, "    committed {more}{}", commits.join("; "))?;
            }
        }
        let ends = of(|fact| matches!(fact, Fact::Exited { .. } | Fact::Ended { .. }));
        for (_, statement) in ends.filter(|(at, _)| *at > 0) {
            let at = self.clock(statement.evidence.place.at);
            match &statement.fact {
                Fact::Exited { .. } => writeln!(out, "    was left at {at}, after its work")?,
                _ => writeln!(out, "    its terminal was closed at {at}, after its work")?,
            }
        }
        Ok(())
    }

    fn statement(&self, row: &Row, statement: &Statement, out: &mut String) -> fmt::Result {
        let said = self.fact(&statement.fact);
        let Evidence { place, quote, by } = &statement.evidence;
        write!(out, "    {said}")?;
        let at = self.clock(place.at);
        let mut notes: Vec<String> = Vec::new();
        // The moment of what goes on is now; a silence names its own.
        let now = matches!(
            statement.fact,
            Fact::Working { .. } | Fact::Silent { .. } | Fact::Unwatched { .. }
        );
        if at != self.clock(row.until) && !now {
            notes.push(at);
        }
        if *by == By::Status && quote.is_empty() && !matches!(statement.fact, Fact::Blocked { .. })
        {
            notes.push("by its own report".to_owned());
        }
        // The words already said are not said again, and those of a dialog or of
        // an interruption say nothing that the statement does not.
        let known = quote.is_empty()
            || said.contains(quote.as_str())
            || matches!(
                statement.fact,
                Fact::Blocked { .. }
                    | Fact::Interrupted
                    | Fact::PullRequest { .. }
                    | Fact::Silent { .. }
                    | Fact::Tests { ok: true, .. }
                    | Fact::Tests {
                        failed: Some(_),
                        ..
                    }
                    | Fact::Unwatched {
                        why: Silence::Idle | Silence::Hung,
                        ..
                    }
            );
        if !known {
            notes.push(format!("on the screen: \"{quote}\""));
        }
        if !notes.is_empty() {
            write!(out, " ({})", notes.join("; "))?;
        }
        writeln!(out)
    }

    fn fact(&self, fact: &Fact) -> String {
        match fact {
            Fact::Unwatched {
                from,
                to,
                back,
                why,
                said,
                helpers,
            } => {
                let end = if *back {
                    ""
                } else {
                    " and has shown nothing since"
                };
                let said = if said.is_empty() {
                    String::new()
                } else {
                    format!(" ({said})")
                };
                format!(
                    "showed nothing for {} while {} worked{end}: {}{said}",
                    length(to.since(*from)),
                    listed(helpers),
                    silence(*why)
                )
            }
            Fact::Blocked { kind, said } => {
                let wants = match kind.as_deref() {
                    Some("permission") => "wants permission",
                    Some("question") => "asks a question",
                    Some("auth") => "wants to be signed in",
                    _ => "is blocked",
                };
                if said.is_empty() {
                    wants.to_owned()
                } else {
                    format!("{wants}: {said}")
                }
            }
            Fact::Asks { question, choices } if choices.is_empty() => format!("asks: {question}"),
            Fact::Asks { question, choices } => {
                format!("asks: {question} [{}]", choices.join(" / "))
            }
            Fact::Error { said } => format!("error: {said}"),
            Fact::Limit { said } => format!("hit a limit: {said}"),
            Fact::Exited { code } => format!("exit code {code}"),
            Fact::Closed { code } => {
                format!("was closed before its turn was over (exit code {code})")
            }
            Fact::Ended {
                signal: Some(signal),
                reason,
            } => format!("ended by signal {signal} ({reason})"),
            Fact::Ended {
                signal: None,
                reason,
            } => format!("ended: {reason}"),
            Fact::Interrupted => "a person interrupted it".to_owned(),
            Fact::Tests {
                tool,
                ok: true,
                passed: Some(0),
                ..
            } => format!("{tool} ran no test at all"),
            Fact::Tests {
                tool,
                ok,
                passed,
                failed,
                ..
            } => {
                let mut said = format!("{tool} tests {}", if *ok { "passed" } else { "failed" });
                let counts: Vec<String> = [(failed, "failed"), (passed, "passed")]
                    .into_iter()
                    .filter_map(|(count, word)| count.map(|count| format!("{count} {word}")))
                    .collect();
                if !counts.is_empty() {
                    let _ = write!(said, ": {}", counts.join(", "));
                }
                said
            }
            Fact::RanAgain { command } => {
                format!("ran again later, with a result that was not on the screen: {command}")
            }
            Fact::Build { tool, ok: true, .. } => format!("{tool} built it"),
            Fact::Build {
                tool,
                ok: false,
                errors: Some(errors),
            } => format!("{tool} failed with {}", many(*errors, "error")),
            Fact::Build { tool, .. } => format!("{tool} failed"),
            Fact::Commit { id, subject } if id.is_empty() => {
                format!("commit (its id was not on the screen) {subject}")
            }
            Fact::Commit { id, subject } if subject.is_empty() => format!("commit {id}"),
            Fact::Commit { id, subject } => format!("commit {id} {subject}"),
            Fact::PullRequest { url, merged: true } => format!("merged {url}"),
            Fact::PullRequest { url, .. } => format!("pull request {url}"),
            Fact::Said { text } => format!("said: {text}"),
            Fact::SaidNotDone { text } => format!("said it is not done: {text}"),
            Fact::Done => "reported that it is done".to_owned(),
            Fact::Idle => "went idle without a result".to_owned(),
            Fact::Returned => "the prompt came back; a shell shows no exit code".to_owned(),
            Fact::Working { doing, progress } => {
                let mut said = "at work".to_owned();
                if let Some(progress) = progress {
                    let _ = write!(said, ", {progress}%");
                }
                if !doing.is_empty() {
                    let _ = write!(said, ": {doing}");
                }
                said
            }
            Fact::Silent { since, whole } => {
                let known = if *whole {
                    ""
                } else {
                    ", as far as it was recorded"
                };
                format!(
                    "nothing new on its screen since {}{known}",
                    self.clock(*since)
                )
            }
            Fact::Other => "something this version cannot word".to_owned(),
        }
    }

    fn supervisors(&self, out: &mut String) -> fmt::Result {
        if self.report.supervisors.is_empty() {
            return Ok(());
        }
        writeln!(out, "\nSUPERVISORS")?;
        for one in &self.report.supervisors {
            let counts = &one.counts;
            let mut names: Vec<String> = Vec::new();
            for uid in &one.helpers {
                let name = self.name(*uid);
                if !names.contains(&name) {
                    names.push(name);
                }
            }
            let tasks: Vec<String> = [
                (counts.waits, "wait"),
                (counts.failed, "failed"),
                (counts.stopped, "stopped"),
                (counts.ended, "ended without a known result"),
                (counts.finished, "finished"),
                (counts.working, "still working"),
                (counts.unknown, "not known"),
            ]
            .into_iter()
            .filter(|(count, _)| *count > 0)
            .map(|(count, word)| format!("{count} {word}"))
            .collect();
            writeln!(
                out,
                "* {} started {}: {}. Their tasks: {}",
                one.terminal,
                many(counts.terminals, "helper"),
                names.join(", "),
                if tasks.is_empty() {
                    "none".to_owned()
                } else {
                    tasks.join(", ")
                }
            )?;
        }
        Ok(())
    }

    fn missing(&self, out: &mut String) -> fmt::Result {
        if self.report.missing.is_empty() {
            return Ok(());
        }
        writeln!(out, "\nNOT RECORDED")?;
        for one in self.interruptions() {
            write!(out, "* {} to {}", self.clock(one.from), self.clock(one.to))?;
            if one.stretches > 1 {
                let gaps = many(one.stretches, "gap");
                write!(out, ", {gaps} of {} in all", length(one.ms))?;
            } else {
                write!(out, " ({})", length(one.ms))?;
            }
            write!(out, ": {}; ", why_missing(one.cause))?;
            match one.uids.as_slice() {
                _ if one.whole => write!(out, "the whole host")?,
                [] => write!(out, "the whole host")?,
                [uid] => write!(out, "{}", self.name(*uid))?,
                many => write!(out, "{} terminals", many.len())?,
            }
            match one.lines {
                Some(lines) => writeln!(out, "; {lines} lines lost")?,
                None => writeln!(out, "; how much was lost is not known")?,
            }
        }
        for late in self.report.missing.iter().filter(|one| one.is_late_start()) {
            writeln!(
                out,
                "* {} began up to {} ms before {} recorded",
                many(late.stretches, "terminal"),
                late.ms,
                if late.stretches == 1 {
                    "it was"
                } else {
                    "they were"
                },
            )?;
        }
        Ok(())
    }

    fn name(&self, uid: TerminalUid) -> String {
        self.report
            .lanes
            .iter()
            .find(|lane| lane.uid == uid)
            .map_or_else(|| uid.to_string(), |lane| lane.terminal.clone())
    }

    fn local(&self, at: Moment) -> u64 {
        at.0.saturating_add_signed(i64::from(self.offset) * 60_000)
    }

    fn clock(&self, at: Moment) -> String {
        let minutes = self.local(at) / MINUTE_MS;
        format!("{:02}:{:02}", minutes / 60 % 24, minutes % 60)
    }

    /// Civil date from days since 1970 (Howard Hinnant's algorithm).
    fn date(&self, at: Moment) -> String {
        let days = self.local(at) / 86_400_000 + 719_468;
        let era = days / 146_097;
        let day_of_era = days % 146_097;
        let year_of_era =
            (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let shifted = (5 * day_of_year + 2) / 153;
        let day = day_of_year - (153 * shifted + 2) / 5 + 1;
        let month = if shifted < 10 {
            shifted + 3
        } else {
            shifted - 9
        };
        let year = year_of_era + era * 400 + u64::from(month <= 2);
        format!("{year:04}-{month:02}-{day:02}")
    }
}

/// The terminal that did again, and under the same supervisor, what this one did
/// not finish.
pub(super) fn started_again<'a>(rows: &'a [Row], row: &Row) -> Option<&'a Row> {
    let open = matches!(row.outcome, Outcome::Failed | Outcome::Stopped);
    rows.iter().find(|later| {
        open && later.uid != row.uid
            && later.terminal == row.terminal
            && later.under == row.under
            && later.from >= row.until
            && matches!(
                later.outcome,
                Outcome::Finished | Outcome::Waits | Outcome::Working
            )
    })
}

/// Whether an agent did it, which could have committed.
fn is_agents(row: &Row) -> bool {
    super::naming::is_agent(std::slice::from_ref(&row.program))
}

fn commit(fact: &Fact) -> Option<String> {
    let Fact::Commit { id, subject } = fact else {
        return None;
    };
    // Recorders before this one told several commits as `first..last`.
    let id = id.replace("..", " to ");
    match (id.is_empty(), subject.is_empty()) {
        (true, true) => None,
        (true, false) => Some(format!("\"{subject}\" (its id was not on the screen)")),
        (false, true) => Some(id),
        (false, false) => Some(format!("{id} {subject}")),
    }
}

/// An agent's words without the marks for bold letters and code.
fn unmarked(text: &str) -> String {
    let text = text.trim_start_matches(['#', ' ']);
    text.replace("**", "").replace('`', "")
}

/// The title above the rows of this one's kind.
pub fn heading(row: &Row) -> &'static str {
    match row.outcome {
        Outcome::Unwatched => "NOBODY SUPERVISED",
        Outcome::Waits => "WAITS FOR YOU",
        Outcome::Failed => "FAILED",
        Outcome::Stopped => "STOPPED BEFORE IT WAS DONE",
        Outcome::Ended => "ENDED, RESULT NOT KNOWN",
        Outcome::Finished => "FINISHED",
        Outcome::Working if row.is_unknown() => "AT WORK WHEN THE RECORDING STOPPED",
        Outcome::Working => "STILL WORKING",
        Outcome::Other => "OTHER",
    }
}

fn silence(why: Silence) -> &'static str {
    match why {
        Silence::Waited => "it waited for a person",
        Silence::Failed => "it had stopped with an error",
        Silence::Idle => "it had finished its own turn",
        Silence::Hung => "it said it was working",
        Silence::Ended => "its program had ended",
        Silence::Unknown => "it did not say why",
    }
}

/// Why nothing was recorded.
pub fn why_missing(cause: GapCause) -> &'static str {
    match cause {
        GapCause::BeforeRecording => "it ran before the recording began",
        GapCause::RecorderDown => "the recorder was not running",
        GapCause::LinkLost => "the connection to the core broke",
        GapCause::CoreRestarted => "the core restarted",
        GapCause::FellBehind => "it printed faster than the recorder read",
        GapCause::StorageFull => "the disk was full",
        GapCause::Paused => "you had paused it",
        GapCause::HostDown => "the host was off or asleep",
        GapCause::Unexplained => "the cause is not known",
        GapCause::ScreensOnly => "only its screen was read now and then, to leave its size alone",
    }
}

fn many(count: u32, what: &str) -> String {
    format!("{count} {what}{}", if count == 1 { "" } else { "s" })
}

fn listed(names: &[String]) -> String {
    match names {
        [] => "a helper".to_owned(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// How long something took, to the minute.
pub fn length(ms: u64) -> String {
    let minutes = ms.saturating_add(MINUTE_MS / 2) / MINUTE_MS;
    match (minutes / 60, minutes % 60) {
        (0, 0) => format!("{} s", ms / 1000),
        (0, minutes) => format!("{minutes} min"),
        (hours, minutes) => format!("{hours} h {minutes:02} min"),
    }
}
