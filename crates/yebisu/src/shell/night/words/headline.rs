//! What a reader wants to know first: who waits since when, what failed and why,
//! when nobody supervised. Worded as in the file of the same name below
//! `yebisu_recall::report::plain`.
use super::{Zone, beside::unseen, clean, length, many};
use std::collections::BTreeSet;
use yebisu_recall::{
    model::TerminalUid,
    report::{Fact, FullReport, Missing, Outcome, Report, Row, Supervisor, plain},
};

/// Tasks of one outcome whose reason is told with the number.
const REASONS: usize = 8;

/// The terminal that did again, and under the same supervisor, what this one did
/// not finish.
fn started_again<'a>(rows: &'a [Row], row: &Row) -> Option<&'a Row> {
    let open = matches!(row.outcome, Outcome::Failed | Outcome::Stopped);
    let mut rows = rows.iter().filter(|_| open);
    rows.find(|later| {
        later.uid != row.uid
            && later.terminal == row.terminal
            && later.under == row.under
            && later.from >= row.until
            && matches!(
                later.outcome,
                Outcome::Finished | Outcome::Waits | Outcome::Working
            )
    })
}

/// That a task was begun anew, for its block.
pub(in super::super) fn again(rows: &[Row], row: &Row, zone: Zone) -> Option<String> {
    let later = started_again(rows, row)?;
    Some(format!(
        "started again {}, see below",
        zone.clock(later.from)
    ))
}

/// The reason of an outcome in a few words.
fn why(rows: &[Row], row: &Row, zone: Zone) -> String {
    let mut why = match row.facts.first().map(|one| &one.fact) {
        Some(Fact::Error { .. }) => "error".to_owned(),
        Some(Fact::Limit { .. }) => "hit a limit".to_owned(),
        Some(Fact::SaidNotDone { .. }) => "said it is not done".to_owned(),
        Some(Fact::Closed { .. }) => "was closed".to_owned(),
        None | Some(Fact::Returned | Fact::Said { .. } | Fact::Idle | Fact::Done) => String::new(),
        Some(fact) => super::fact(fact, zone),
    };
    if let Some(later) = started_again(rows, row) {
        let how = match later.outcome {
            Outcome::Finished => "that one finished",
            _ => "that one goes on",
        };
        why.push_str(&format!(
            "; started again, {how} {}",
            zone.clock(later.until)
        ));
    }
    why
}

/// The terminals with such a task, each once, with the one thing that a reader asks
/// next: since when it waits, why it failed, when nobody supervised.
pub(in super::super) fn names(
    full: &FullReport,
    (outcome, unknown): (Outcome, bool),
    name: &dyn Fn(TerminalUid) -> String,
    zone: Zone,
) -> Vec<String> {
    let rows = full.rows.iter();
    let rows = rows.filter(|row| row.outcome == outcome && row.is_unknown() == unknown);
    let rows: Vec<&Row> = rows.collect();
    let few = rows.len() <= REASONS;
    let mut names: Vec<(TerminalUid, u32, String)> = Vec::new();
    for row in rows {
        let why = match outcome {
            Outcome::Waits => format!("since {}", zone.clock(row.until)),
            Outcome::Failed | Outcome::Stopped if few => why(&full.rows, row, zone),
            Outcome::Unwatched => unwatched(full, row, zone),
            _ => String::new(),
        };
        let same = names.iter_mut().find(|(uid, ..)| *uid == row.uid);
        match same.filter(|_| outcome != Outcome::Unwatched) {
            // The reasons of several tasks stand below.
            Some((_, times, known)) => {
                *times += 1;
                if *known != why && outcome != Outcome::Waits {
                    known.clear();
                }
            }
            None => names.push((row.uid, 1, why)),
        }
    }
    let worded = names.into_iter().map(|(uid, times, why)| {
        let name = name(uid);
        match (times, why.as_str()) {
            (1, "") => name,
            (1, why) if outcome == Outcome::Unwatched => format!("{name} {why}"),
            (1, why) => format!("{name} ({})", clean(why)),
            (times, "") => format!("{name} ({times} tasks)"),
            (times, why) => format!("{name} ({times} tasks, {})", clean(why)),
        }
    });
    worded.collect()
}

/// When nobody supervised, and how much of that time nobody saw.
fn unwatched(full: &FullReport, row: &Row, zone: Zone) -> String {
    let Some(Fact::Unwatched { from, to, .. }) = row.facts.first().map(|one| &one.fact) else {
        return String::new();
    };
    format!(
        "from {} to {} ({}{})",
        zone.clock(*from),
        zone.clock(*to),
        length(to.since(*from)),
        unseen(full, row, *from, *to)
    )
}

/// How many commits there are. Without Git only those are known that a screen or a
/// record showed.
pub(in super::super) fn commits(full: &FullReport) -> String {
    let told: BTreeSet<TerminalUid> = full
        .beside
        .repositories
        .iter()
        .flat_map(|one| one.terminals.iter().copied())
        .collect();
    let mut makers = full.rows.iter().filter(|row| row.commits > 0);
    let least = match makers.all(|row| told.contains(&row.uid)) {
        true => "",
        false => "At least ",
    };
    format!("{least}{}", many(full.counts.commits, "commit"))
}

/// Whose tests fail at the end, whatever became of the work. What counts as that is
/// decided in the plain report, so its line is taken as it is.
pub(in super::super) fn failing_tests(report: &Report) -> Option<String> {
    let plain = plain::render(report, 0);
    let mut lines = plain.lines().take_while(|line| !line.is_empty());
    let line = lines.find(|line| line.starts_with("Tests that fail at the end: "))?;
    Some(clean(line))
}

/// The gaps, those of one cause at one time as one: an interruption of the host
/// reaches its terminals one after the other. Late starts come last.
pub(in super::super) fn interruptions(report: &Report) -> Vec<Missing> {
    /// Between the ends of two that belong together.
    const APART_MS: u64 = 15_000;
    let (late, gaps): (Vec<&Missing>, Vec<&Missing>) =
        report.missing.iter().partition(|one| one.is_late_start());
    let mut all: Vec<Missing> = Vec::new();
    for gap in gaps {
        let same = all.iter_mut().find(|one| {
            one.cause == gap.cause
                && one.from <= gap.to.plus(APART_MS)
                && gap.from <= one.to.plus(APART_MS)
        });
        let Some(one) = same else {
            all.push(gap.clone());
            continue;
        };
        one.from = one.from.min(gap.from);
        one.to = one.to.max(gap.to);
        one.stretches = one.stretches.max(gap.stretches);
        one.ms = one.ms.max(gap.ms);
        one.lines = one.lines.zip(gap.lines).map(|(a, b)| a.saturating_add(b));
        if one.uids.is_empty() || gap.uids.is_empty() {
            // The whole host.
            one.uids.clear();
            continue;
        }
        let known: BTreeSet<TerminalUid> = one.uids.iter().copied().collect();
        let new = gap.uids.iter().filter(|uid| !known.contains(uid));
        one.uids.extend(new);
    }
    all.extend(late.into_iter().cloned());
    all
}

/// A terminal that started others, and how their tasks stand.
pub(in super::super) fn supervisor(
    one: &Supervisor,
    name: &dyn Fn(TerminalUid) -> String,
) -> String {
    let counts = &one.counts;
    let mut names: Vec<String> = Vec::new();
    for uid in &one.helpers {
        let name = name(*uid);
        if !names.contains(&name) {
            names.push(name);
        }
    }
    let tasks = [
        (counts.waits, "wait"),
        (counts.failed, "failed"),
        (counts.stopped, "stopped"),
        (counts.ended, "ended without a known result"),
        (counts.finished, "finished"),
        (counts.working, "still working"),
        (counts.unknown, "not known"),
    ];
    let tasks = tasks.into_iter().filter(|(count, _)| *count > 0);
    let tasks: Vec<String> = tasks
        .map(|(count, word)| format!("{count} {word}"))
        .collect();
    let tasks = match tasks.as_slice() {
        [] => "none".to_owned(),
        tasks => tasks.join(", "),
    };
    format!(
        "{} started {}: {}. Their tasks: {tasks}",
        name(one.uid),
        many(counts.terminals, "helper"),
        names.join(", ")
    )
}

#[cfg(test)]
#[path = "headline_tests.rs"]
mod tests;
