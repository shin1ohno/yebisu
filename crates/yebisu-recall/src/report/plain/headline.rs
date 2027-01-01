//! The lines at the top: who needs the reader, what failed and why, whether
//! somebody supervised, what was made, and what is missing. Most questions of a
//! morning end here.

use super::{MINUTE_MS, Page, length, listed, many, why_missing};
use crate::{
    model::{GapCause, Moment},
    report::{Fact, Outcome, Row, closing},
};
use std::fmt::{self, Write};

/// Names in one line.
const NAMES: usize = 16;
/// Failures whose reason is named in that line.
const REASONS: usize = 8;
/// Interruptions named at the top.
const GAPS: usize = 3;
/// Stretches without supervision named at the top.
const STRETCHES: u32 = 3;

impl Page<'_> {
    pub(super) fn headline(&self, out: &mut String) -> fmt::Result {
        let report = self.report;
        let counts = &report.counts;
        writeln!(
            out,
            "{} {} to {} ({}), {}",
            self.date(report.from),
            self.clock(report.from),
            self.clock(report.to),
            length(report.to.since(report.from)),
            many(counts.terminals, "terminal")
        )?;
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
            let names = self.names(outcome, unknown);
            if !names.is_empty() {
                write!(out, ": {}", names.join(", "))?;
            }
            if outcome == Outcome::Waits {
                self.asks_as_well(out)?;
            }
            writeln!(out)?;
        }
        self.tests(out)?;
        self.watched(out)?;
        self.commits(out)?;
        self.requests(out)?;
        self.gaps(out)?;
        self.rest(out)
    }

    /// Tasks that failed can have a question, too.
    fn asks_as_well(&self, out: &mut String) -> fmt::Result {
        let mut names: Vec<&str> = Vec::new();
        for row in &self.report.rows {
            let asks = row
                .facts
                .iter()
                .any(|one| matches!(one.fact, Fact::Asks { .. } | Fact::Blocked { .. }));
            let name = row.terminal.as_str();
            if row.outcome == Outcome::Failed && asks && !names.contains(&name) {
                names.push(name);
            }
        }
        match names.as_slice() {
            [] => Ok(()),
            names if names.len() > NAMES => {
                write!(out, "; {} failed ones ask as well", names.len())
            }
            names => write!(out, "; {} failed and asks as well", names.join(", ")),
        }
    }

    /// The terminals with a task in this state, each once, with the one thing
    /// that a reader asks next: since when, or why.
    fn names(&self, outcome: Outcome, unknown: bool) -> Vec<String> {
        let rows: Vec<&Row> = self
            .report
            .rows
            .iter()
            .filter(|row| row.outcome == outcome && row.is_unknown() == unknown)
            .collect();
        let mut names: Vec<(&str, u32, String)> = Vec::new();
        let few = rows.len() <= REASONS;
        for row in rows {
            let same = names.iter_mut().find(|(name, ..)| *name == row.terminal);
            let why = match outcome {
                Outcome::Waits => format!("since {}", self.clock(row.until)),
                Outcome::Failed | Outcome::Stopped if few => self.why(row),
                _ => String::new(),
            };
            match same {
                // The reasons of several tasks stand below.
                Some((_, times, known)) => {
                    *times += 1;
                    if *known != why && outcome != Outcome::Waits {
                        known.clear();
                    }
                }
                None => names.push((&row.terminal, 1, why)),
            }
        }
        let more = names.len().saturating_sub(NAMES);
        names.truncate(NAMES);
        let mut names: Vec<String> = names
            .into_iter()
            .map(|(name, times, why)| match (times, why.as_str()) {
                (1, "") => name.to_owned(),
                (times, "") => format!("{name} ({times} tasks)"),
                (1, why) => format!("{name} ({why})"),
                (times, why) => format!("{name} ({times} tasks, {why})"),
            })
            .collect();
        if more > 0 {
            names.push(format!("and {more} more"));
        }
        names
    }

    /// The reason of an outcome in a few words.
    fn why(&self, row: &Row) -> String {
        let Some(statement) = row.facts.first() else {
            return String::new();
        };
        let mut why = match &statement.fact {
            Fact::Error { .. } => "error".to_owned(),
            Fact::Limit { .. } => "hit a limit".to_owned(),
            Fact::SaidNotDone { .. } => "said it is not done".to_owned(),
            Fact::Closed { .. } => "was closed".to_owned(),
            Fact::Interrupted => "a person interrupted it".to_owned(),
            Fact::Returned | Fact::Said { .. } | Fact::Idle | Fact::Done => String::new(),
            fact => self.fact(fact),
        };
        if let Some(later) = super::started_again(&self.report.rows, row) {
            let _ = write!(
                why,
                "; started again, {} {}",
                if later.outcome == Outcome::Finished {
                    "that one finished"
                } else {
                    "that one goes on"
                },
                self.clock(later.until)
            );
        }
        why
    }

    /// Whose tests fail at the end, whatever became of the work.
    fn tests(&self, out: &mut String) -> fmt::Result {
        let mut all: Vec<(&str, String)> = Vec::new();
        for row in &self.report.rows {
            let failed = |one: &Fact| matches!(one, Fact::Tests { ok: false, .. });
            let mut facts = row.facts.iter().map(|one| &one.fact);
            let what = if facts.any(failed) {
                // The names of what failed follow the number.
                let names = facts.map_while(|one| match one {
                    Fact::Error { said } => Some(test_name(said)),
                    _ => None,
                });
                let names: Vec<&str> = names.collect();
                // The line that counts can be the one that names.
                let only = row.facts.iter().find(|one| failed(&one.fact));
                let only = only.map_or("", |one| one.evidence.quote.as_str());
                match names.is_empty() && test_name(only) != only {
                    true => test_name(only).to_owned(),
                    false => names.join(", "),
                }
            } else if let Some(Fact::SaidNotDone { text }) = row.facts.first().map(|one| &one.fact)
                && ["test", "テスト"].iter().any(|word| text.contains(word))
            {
                "said so".to_owned()
            } else if row.facts.iter().any(|one| {
                // Nobody saw the run, and the agent names a failure that it left.
                matches!(&one.fact, Fact::Said { text } if closing::explains_failure(std::slice::from_ref(text)))
            }) {
                "said so".to_owned()
            } else {
                continue;
            };
            match all.iter_mut().find(|(name, _)| *name == row.terminal) {
                Some((_, known)) if known.is_empty() => *known = what,
                Some((_, known)) if !what.is_empty() && !known.contains(&what) => {
                    *known = format!("{known}, {what}");
                }
                Some(_) => {}
                None => all.push((&row.terminal, what)),
            }
        }
        let all = all.into_iter().map(|(name, what)| match what.is_empty() {
            true => name.to_owned(),
            false => format!("{name} ({what})"),
        });
        let mut all: Vec<String> = all.collect();
        if all.is_empty() {
            return Ok(());
        }
        let more = all.len().saturating_sub(NAMES);
        all.truncate(NAMES);
        write!(out, "Tests that fail at the end: {}", all.join(", "))?;
        match more {
            0 => writeln!(out),
            more => writeln!(out, " and {more} more"),
        }
    }

    /// Whether somebody looked after the helpers.
    fn watched(&self, out: &mut String) -> fmt::Result {
        let counts = &self.report.counts;
        if counts.unwatched == 0 {
            if self.report.supervisors.is_empty() {
                return Ok(());
            }
            write!(
                out,
                "No 30 minutes without supervision were seen while helpers worked"
            )?;
            return match self.longest_rest() {
                Some((name, from, to)) => writeln!(
                    out,
                    "; the longest rest was {} of {name}, {} to {}.",
                    length(to.since(from)),
                    self.clock(from),
                    self.clock(to)
                ),
                None => writeln!(out, "."),
            };
        }
        let mut told = 0_u32;
        for row in &self.report.rows {
            let Some(Fact::Unwatched {
                from, to, helpers, ..
            }) = row.facts.first().map(|one| &one.fact)
            else {
                continue;
            };
            if told == STRETCHES {
                break;
            }
            told += 1;
            writeln!(
                out,
                "Nobody supervised from {} to {} ({}{}): {} showed nothing while {} worked.",
                self.clock(*from),
                self.clock(*to),
                length(to.since(*from)),
                self.unseen(row, *from, *to),
                row.terminal,
                listed(helpers)
            )?;
        }
        let more = counts.unwatched.saturating_sub(told);
        if more > 0 {
            writeln!(out, "Supervision stopped {more} more times, listed below.")?;
        }
        Ok(())
    }

    /// Who made how many commits, and which agents made none that was seen.
    fn commits(&self, out: &mut String) -> fmt::Result {
        let rows = &self.report.rows;
        let mut makers: Vec<(&str, u32)> = Vec::new();
        for row in rows.iter().filter(|row| row.commits > 0) {
            match makers.iter_mut().find(|(name, _)| *name == row.terminal) {
                Some((_, count)) => *count = count.saturating_add(row.commits),
                None => makers.push((&row.terminal, row.commits)),
            }
        }
        makers.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
        let all = self.report.counts.commits;
        // Without Git only those are known that a screen or a record showed.
        let counted = rows
            .iter()
            .filter(|row| row.commits > 0)
            .all(|row| self.is_counted(row));
        let least = if counted { "" } else { "At least " };
        write!(out, "{least}{}", many(all, "commit"))?;
        let more = makers.len().saturating_sub(NAMES);
        for (at, (name, count)) in makers.iter().take(NAMES).enumerate() {
            let sign = if at == 0 { ": " } else { ", " };
            write!(out, "{sign}{name} {count}")?;
        }
        if more > 0 {
            write!(out, " and {more} more terminals")?;
        }
        let known = makers.iter().map(|(_, count)| *count).sum::<u32>();
        let others = all.saturating_sub(known);
        if others > 0 && self.report.omitted == 0 {
            write!(out, ", {others} by nobody that was recorded")?;
        }
        let mut none: Vec<&str> = Vec::new();
        let mut sure = true;
        for row in rows.iter().filter(|row| row.outcome != Outcome::Unwatched) {
            let name = row.terminal.as_str();
            let made = makers.iter().any(|(maker, _)| *maker == name);
            if super::is_agents(row) && !made && !none.contains(&name) {
                none.push(name);
                sure &= self.is_counted(row);
            }
        }
        // With none at all, the number says it.
        if all > 0 && !none.is_empty() && none.len() <= NAMES {
            let seen = if sure { "" } else { " seen" };
            write!(out, "; none{seen} from {}", none.join(", "))?;
        }
        writeln!(out)
    }

    fn requests(&self, out: &mut String) -> fmt::Result {
        let all = self.report.counts.pull_requests;
        write!(out, "{}", many(all, "pull request"))?;
        let mut merged = 0;
        let mut told = 0;
        for row in self.report.rows.iter() {
            let urls = row.facts.iter().filter_map(|one| match &one.fact {
                Fact::PullRequest { url, merged } => Some((url, *merged)),
                _ => None,
            });
            for (url, is_merged) in urls {
                merged += u32::from(is_merged);
                if told < NAMES {
                    let sign = if told == 0 { ": " } else { ", " };
                    write!(out, "{sign}{} ({})", short(url), row.terminal)?;
                }
                told += 1;
            }
        }
        match (all, merged) {
            (0, 0) => writeln!(out),
            (_, 0) => writeln!(out, "; no merge was seen"),
            (_, merged) => writeln!(out, "; {merged} merged"),
        }
    }

    /// When nothing was recorded, and why.
    fn gaps(&self, out: &mut String) -> fmt::Result {
        if self.report.missing.is_empty() {
            return writeln!(out, "No gap in the recording.");
        }
        let gaps = self.interruptions();
        if gaps.is_empty() {
            return writeln!(
                out,
                "No gap in the recording of a second or more; see the end."
            );
        }
        write!(out, "Not recorded: ")?;
        for (at, gap) in gaps.iter().take(GAPS).enumerate() {
            let sign = if at == 0 { "" } else { "; " };
            write!(
                out,
                "{sign}{} to {}, {}",
                self.clock(gap.from),
                self.clock(gap.to),
                why_missing(gap.cause)
            )?;
        }
        match gaps.len().saturating_sub(GAPS) {
            0 => writeln!(out, "."),
            more => writeln!(out, "; {more} more, listed below."),
        }
    }

    /// The gaps, those of one cause that overlap as one: an interruption of the
    /// host reaches its terminals one after the other.
    pub(super) fn interruptions(&self) -> Vec<Interruption> {
        let mut all: Vec<Interruption> = Vec::new();
        let gaps = self.report.missing.iter();
        for gap in gaps.filter(|gap| !gap.is_late_start()) {
            let same = all.iter_mut().find(|one| {
                one.cause == gap.cause
                    && one.from.0 <= gap.to.0.saturating_add(MINUTE_MS / 4)
                    && gap.from.0 <= one.to.0.saturating_add(MINUTE_MS / 4)
            });
            let one = match same {
                Some(one) => one,
                None => {
                    all.push(Interruption {
                        cause: gap.cause,
                        from: gap.from,
                        to: gap.to,
                        whole: false,
                        uids: Vec::new(),
                        stretches: 0,
                        ms: 0,
                        lines: Some(0),
                    });
                    let last = all.len() - 1;
                    &mut all[last]
                }
            };
            one.from = one.from.min(gap.from);
            one.to = one.to.max(gap.to);
            one.whole |= gap.uids.is_empty();
            one.stretches = one.stretches.max(gap.stretches);
            one.ms = one.ms.max(gap.ms);
            one.lines = one.lines.zip(gap.lines).map(|(a, b)| a.saturating_add(b));
            for uid in &gap.uids {
                if !one.uids.contains(uid) {
                    one.uids.push(*uid);
                }
            }
        }
        all
    }

    /// What the counts above leave out.
    fn rest(&self, out: &mut String) -> fmt::Result {
        let report = self.report;
        let quiet: Vec<&str> = report
            .lanes
            .iter()
            .filter(|lane| !report.rows.iter().any(|row| row.uid == lane.uid))
            .map(|lane| lane.terminal.as_str())
            .collect();
        // A row that was left out is no proof that nothing happened.
        let whole = report.omitted == 0 && report.dropped == 0;
        if whole && !quiet.is_empty() && quiet.len() <= NAMES {
            writeln!(out, "Nothing to tell about {}.", quiet.join(", "))?;
        }
        if report.counts.unlisted > 0 {
            writeln!(
                out,
                "{} not listed: steps of an agent's work, or too short to matter.",
                many(report.counts.unlisted, "command")
            )?;
        }
        Ok(())
    }
}

/// The name in `test a::b ... FAILED`, `--- FAIL: TestB (0.01s)`, `✖ b (1.2ms)` or
/// `not ok 3 - b`.
fn test_name(said: &str) -> &str {
    let cargo = said
        .strip_prefix("test ")
        .and_then(|rest| rest.split_once(" ... "));
    let timed = ["--- FAIL: ", "✖ "].iter();
    let mut timed = timed.filter_map(|sign| said.strip_prefix(sign)?.rsplit_once(" ("));
    let tap = || {
        said.strip_prefix("not ok ")?
            .split_once(" - ")
            .map(|(_, name)| name)
    };
    let name = cargo.or_else(|| timed.next()).map(|(name, _)| name);
    name.or_else(tap).unwrap_or(said)
}

/// Gaps of one cause at one time.
pub(super) struct Interruption {
    pub cause: GapCause,
    pub from: Moment,
    pub to: Moment,
    /// The whole host was not recorded.
    pub whole: bool,
    pub uids: Vec<crate::model::TerminalUid>,
    pub stretches: u32,
    /// The longest of them.
    pub ms: u64,
    pub lines: Option<u64>,
}

/// `https://github.com/acme/notes-sync/pull/11` as `acme/notes-sync #11`.
fn short(url: &str) -> String {
    let parts = url
        .split_once("/pull/")
        .or_else(|| url.split_once("/-/merge_requests/"))
        .or_else(|| url.split_once("/merge_requests/"))
        .or_else(|| url.rsplit_once('#'));
    let Some((repository, number)) = parts.filter(|(repository, _)| !repository.is_empty()) else {
        return url.to_owned();
    };
    let path: Vec<&str> = repository.rsplit('/').take(2).collect();
    match path.as_slice() {
        [project, owner] => format!("{owner}/{project} #{number}"),
        _ => format!("{repository} #{number}"),
    }
}
