//! Answers as text for a person, or as JSON for a program.

use crate::{
    Error, Result,
    control::{Progress, Status},
    store::verify::{Checked, Summary},
};
use serde::Serialize;
use std::fmt::Write;
use yebisu_recall::{index::Hit, model::Moment};

const DAY: u64 = 86_400_000;

pub fn json(value: &impl Serialize) -> Result<String> {
    serde_json::to_string(value).map_err(|error| Error::io("JSON")(error.into()))
}

/// A moment in UTC, to the second.
pub fn time(at: Moment) -> String {
    if at == Moment(0) {
        return "-".to_owned();
    }
    let (days, rest) = (at.0 / DAY, at.0 % DAY / 1000);
    // Days since 0000-03-01, in eras of 400 years (Howard Hinnant's algorithm).
    let days = days + 719_468;
    let day_of_era = days % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = days / 146_097 * 400 + year_of_era + u64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest / 60 % 60,
        rest % 60
    )
}

/// How long ago, in one unit.
fn ago(ms: u64) -> String {
    match ms / 1000 {
        seconds @ 0..=119 => format!("{seconds} s"),
        seconds @ 120..=7199 => format!("{} min", seconds / 60),
        seconds @ 7200..=172_799 => format!("{} h", seconds / 3600),
        seconds => format!("{} days", seconds / 86_400),
    }
}

pub fn size(bytes: u64) -> String {
    match bytes as f64 {
        bytes if bytes < 1e6 => format!("{:.0} kB", bytes / 1e3),
        bytes if bytes < 1e9 => format!("{:.1} MB", bytes / 1e6),
        bytes => format!("{:.1} GB", bytes / 1e9),
    }
}

pub fn status(status: &Status, now: Moment) -> String {
    let mut out = String::new();
    let health = &status.health;
    // Writing into a string does not fail.
    let _ = match (health.recording, health.alive_at) {
        (true, _) => writeln!(
            out,
            "recording for {}, {} terminals, {} paused",
            ago(now.since(status.since)),
            health.terminals,
            health.paused
        ),
        (false, Some(at)) => writeln!(
            out,
            "NOT RECORDING; last sign of life {} ago ({})",
            ago(now.since(at)),
            time(at)
        ),
        (false, None) => writeln!(out, "NOT RECORDING, and never did"),
    };
    let _ = writeln!(
        out,
        "stored: {} of at most {}",
        size(health.stored_bytes),
        size(health.limit_bytes)
    );
    if health.recording && !status.storage_works {
        out.push_str("THE DISK TAKES NOTHING; events wait in memory and will be lost soon\n");
    }
    if status.losses.is_empty() {
        out.push_str("losses in the last 24 hours: none\n");
    } else {
        let _ = writeln!(out, "losses in the last 24 hours: {}", health.gaps_today);
        for (cause, count) in &status.losses {
            let _ = writeln!(out, "  {count:>5}  {cause}");
        }
    }
    for (server, problem) in &status.herdr1 {
        if let Some(problem) = problem {
            let _ = writeln!(out, "not recorded: {server}: {problem}");
        }
    }
    if status.capture.aside > 0 {
        let _ = writeln!(
            out,
            "{} terminals are only looked at now and then, for a viewer would change their size",
            status.capture.aside
        );
    }
    for (server, losses) in &status.herdr1_losses {
        if losses.unheard > 0 {
            let _ = writeln!(
                out,
                "{server}: {} times a pane may have come and gone unseen",
                losses.unheard
            );
        }
    }
    for terminal in &status.open {
        let _ = writeln!(
            out,
            "  {:<9} {}  {}:{}{}",
            terminal.state,
            &terminal.uid.to_string()[..8],
            terminal.session,
            terminal.address,
            terminal
                .name
                .as_ref()
                .map_or(String::new(), |name| format!("  {}", plain(name))),
        );
    }
    out.truncate(out.trim_end().len());
    out
}

/// A line that was found, for a person.
pub fn hit(hit: &Hit, name: &str) -> String {
    let (before, after) = (hit.cut.0, hit.cut.1);
    let text = hit.text.replace('\n', " / ");
    format!(
        "{}  {} {}  {}\n    {}{}{}",
        time(hit.rank.at),
        hit.rank.uid,
        hit.rank.seq,
        plain(name),
        if before { "…" } else { "" },
        plain(&text),
        if after { "…" } else { "" },
    )
}

/// What an import read, or would read.
pub fn import(progress: &Progress, dry_run: bool) -> String {
    let mut out = format!(
        "{} session records, {} of them {}: {} lines, {} of text",
        progress.files,
        progress.read,
        if dry_run { "to be read" } else { "read" },
        progress.lines,
        size(progress.text),
    );
    for (count, what) in [
        (progress.unwanted, "are excluded by config.toml"),
        (progress.unreadable, "do not open or read to their end"),
        (progress.unseen, "places could not be looked at"),
    ] {
        if count > 0 {
            let _ = write!(out, "\n{count} {what}");
        }
    }
    out
}

/// A name without anything that a terminal obeys.
pub fn plain(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).collect()
}

pub const CHECKED: &str = "\
uid       terminal              state      from                  to                    segs  entries     stored  gaps  covered  problems";

pub fn checked(checked: &Checked) -> String {
    let name = plain(&format!("{}:{}", checked.session, checked.address));
    let mut line = format!(
        "{:<8}  {name:<20}  {:<9}  {:<20}  {:<20}  {:>4}  {:>7}  {:>9}  {:>4}  {:>7}  {}",
        checked.uid.get(..8).unwrap_or_default(),
        checked.state,
        time(checked.from),
        time(checked.to),
        checked.segments,
        checked.entries,
        size(checked.stored_bytes),
        checked.gaps,
        checked.covered,
        if checked.problems.is_empty() {
            "-".to_owned()
        } else {
            checked.problems.len().to_string()
        },
    );
    for problem in &checked.problems {
        line.push_str("\n          ! ");
        line.push_str(problem);
    }
    line
}

pub fn summary(summary: &Summary) -> String {
    format!(
        "\n{} terminals, {} segments, {} entries; {} times without a recorder; \
         {} gaps where something may be missing, {} where nothing is\n{}{}",
        summary.terminals,
        summary.segments,
        summary.entries,
        summary.outages,
        summary.gaps,
        summary.covered,
        match summary.found_before {
            0 => String::new(),
            count => format!(
                "{count} files were found damaged or missing before; what was in them is lost\n"
            ),
        },
        match summary.problems {
            0 => "everything reads, and every hole is declared".to_owned(),
            count => format!("{count} PROBLEMS"),
        }
    )
}
