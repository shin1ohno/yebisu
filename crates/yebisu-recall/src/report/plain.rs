//! The report as plain text, for a terminal and for tests. What needs the
//! reader comes first, and every line can be read alone.

use super::{By, Evidence, Fact, Missing, NamedBy, Outcome, Report, Row, Silence, words};
use crate::model::{GapCause, Moment, TerminalUid};
use std::fmt::{self, Write};

const MINUTE_MS: u64 = 60_000;
/// Names in one line of the headline.
const NAMES: usize = 16;

/// Times are shown in the reader's zone, `offset` minutes east of UTC.
pub fn render(report: &Report, offset: i32) -> String {
    let mut out = String::new();
    // Writing into a string cannot fail.
    let _ = Page { report, offset }.write(&mut out);
    // A report may come from a host that did not clean it.
    out.retain(|c| c == '\n' || !words::is_unsafe(c));
    out
}

/// What a statement says; terminals are named as in `report`.
pub fn fact(report: &Report, fact: &Fact, offset: i32) -> String {
    let mut text = Page { report, offset }.fact(fact);
    text.retain(|c| !words::is_unsafe(c));
    text
}

struct Page<'a> {
    report: &'a Report,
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
                writeln!(out, "\n{group}")?;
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
        self.missing(out)?;
        if self.report.dropped > 0 {
            writeln!(
                out,
                "\n{} left out: the recording did not show their evidence.",
                many(self.report.dropped, "row")
            )?;
        }
        Ok(())
    }

    fn headline(&self, out: &mut String) -> fmt::Result {
        let report = self.report;
        let counts = &report.counts;
        writeln!(
            out,
            "{} {} to {} ({})",
            self.date(report.from),
            self.clock(report.from),
            self.clock(report.to),
            length(report.to.since(report.from))
        )?;
        // The names answer most questions without reading on.
        for (outcome, unknown, count, words) in [
            (Outcome::Waits, false, counts.waits, "wait for you"),
            (Outcome::Failed, false, counts.failed, "failed"),
            (
                Outcome::Stopped,
                false,
                counts.stopped,
                "stopped before the end",
            ),
            (Outcome::Ended, false, counts.ended, "ended, result unknown"),
            (Outcome::Finished, false, counts.finished, "finished"),
            (Outcome::Working, false, counts.working, "still working"),
            (
                Outcome::Working,
                true,
                counts.unknown,
                "at work when their recording stopped",
            ),
        ] {
            // Two that are rare are named only when there are some.
            if count == 0 && (unknown || outcome == Outcome::Ended) {
                continue;
            }
            write!(out, "{count:>3} {words}")?;
            let names = self.terminals(outcome, unknown);
            if !names.is_empty() {
                write!(out, ": {}", names.join(", "))?;
            }
            writeln!(out)?;
        }
        writeln!(
            out,
            "{}, {}, {}",
            many(counts.terminals, "terminal"),
            many(counts.commits, "commit"),
            many(counts.pull_requests, "pull request")
        )?;
        match counts.unwatched {
            0 if report.supervisors.is_empty() => {}
            0 => writeln!(out, "Supervision never stopped for 30 minutes or more.")?,
            count => writeln!(out, "Supervision stopped {}.", times(count))?,
        }
        if report.missing.is_empty() {
            writeln!(out, "No gap in the recording.")?;
        } else {
            let stretches = report
                .missing
                .iter()
                .fold(0_u32, |sum, one| sum.saturating_add(one.stretches));
            writeln!(
                out,
                "Not everything was recorded: {}, listed below.",
                many(stretches, "gap")
            )?;
        }
        if counts.unlisted > 0 {
            writeln!(
                out,
                "{} not listed.",
                many(counts.unlisted, "small command")
            )?;
        }
        Ok(())
    }

    /// The terminals with a task in this state, each once.
    fn terminals(&self, outcome: Outcome, unknown: bool) -> Vec<&str> {
        let mut names: Vec<&str> = Vec::new();
        for row in &self.report.rows {
            let same = row.outcome == outcome && row.is_unknown() == unknown;
            if same && !names.contains(&row.terminal.as_str()) {
                names.push(&row.terminal);
            }
        }
        if names.len() > NAMES {
            names.truncate(NAMES);
            names.push("and more");
        }
        names
    }

    fn row(&self, row: &Row, out: &mut String) -> fmt::Result {
        write!(out, "* {}", row.task)?;
        if row.named_by != NamedBy::Terminal || row.task != row.terminal {
            write!(out, " [{}]", row.terminal)?;
        }
        if !row.program.is_empty() && row.program != row.task {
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
            _ => write!(out, ", {} to {until}", self.clock(row.from))?,
        }
        if let Some(since) = row.unknown_since {
            write!(out, "; not recorded after {}", self.clock(since))?;
        }
        if row.commits > 0 {
            write!(out, ", {}", many(row.commits, "commit"))?;
        }
        writeln!(out)?;
        for statement in &row.facts {
            let said = self.fact(&statement.fact);
            let Evidence { place, quote, by } = &statement.evidence;
            let at = self.clock(place.at);
            write!(out, "    {said}")?;
            // The words already said are not said again as a quote.
            let quote = (!quote.is_empty() && !said.contains(quote.as_str())).then_some(quote);
            match (by, quote) {
                (By::Status, None) => writeln!(out, " ({at}, by its own report)")?,
                (By::Status, Some(quote)) => {
                    writeln!(
                        out,
                        " ({at}, by its own report; on the screen: \"{quote}\")"
                    )?;
                }
                (By::Screen, Some(quote)) => writeln!(out, " ({at}: \"{quote}\")")?,
                (_, Some(quote)) => writeln!(out, " ({at}; on the screen: \"{quote}\")")?,
                (_, None) => writeln!(out, " ({at})")?,
            }
        }
        Ok(())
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
            writeln!(
                out,
                "* {}: {}, whose tasks: {} wait, {} failed, {} stopped, {} finished, {} still working{}",
                one.terminal,
                many(counts.terminals, "helper"),
                counts.waits,
                counts.failed,
                counts.stopped,
                counts.finished,
                counts.working,
                match counts.unknown {
                    0 => String::new(),
                    unknown => format!(", {unknown} not known"),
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
        for one in &self.report.missing {
            let Missing {
                cause,
                from,
                to,
                stretches,
                ms,
                lines,
                uids,
            } = one;
            if one.is_late_start() {
                writeln!(
                    out,
                    "* {} began up to {ms} ms before {} recorded",
                    many(*stretches, "terminal"),
                    if *stretches == 1 {
                        "it was"
                    } else {
                        "they were"
                    },
                )?;
                continue;
            }
            write!(out, "* {} to {}", self.clock(*from), self.clock(*to))?;
            if *stretches > 1 {
                write!(
                    out,
                    ", {} of {} in all",
                    many(*stretches, "gap"),
                    length(*ms)
                )?;
            } else {
                write!(out, " ({})", length(*ms))?;
            }
            write!(out, ": {}; ", why_missing(*cause))?;
            match uids.as_slice() {
                [] => write!(out, "the whole host")?,
                [uid] => write!(out, "{}", self.name(*uid))?,
                many => write!(out, "{} terminals", many.len())?,
            }
            match lines {
                Some(lines) => writeln!(out, "; {lines} lines lost")?,
                None => writeln!(out, "; how much was lost is not known")?,
            }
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
    }
}

fn many(count: u32, what: &str) -> String {
    format!("{count} {what}{}", if count == 1 { "" } else { "s" })
}

fn times(count: u32) -> String {
    match count {
        1 => "once".to_owned(),
        count => format!("{count} times"),
    }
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
