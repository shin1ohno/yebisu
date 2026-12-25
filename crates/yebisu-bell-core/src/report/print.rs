//! The report as text for a terminal: English, fixed width, times in the
//! offset the caller chose. Few questions are printed as counts.

use super::{
    Audit, Coverage, FEW, Report, Row, Share, Span, Tally, Times,
    judge::short,
    words::{apple, broken, civil, class, decision, ended, fault, length, measured, why},
};
use crate::id::DeviceId;
use std::fmt::Write as _;

const DAY_MS: i64 = 86_400_000;
const NOTHING: &str = "-";

/// The whole report, one line per question and device at the end.
pub fn text(report: &Report) -> String {
    let mut out = String::new();
    head(&mut out, report);
    wrong(&mut out, report, &report.audit);
    notices(&mut out, report);
    times(&mut out, report);
    answers(&mut out, report);
    records(&mut out, report);
    rows(&mut out, report);
    out
}

fn head(out: &mut String, report: &Report) {
    let covered = |pick: fn(&Coverage) -> Option<u64>| report.records.iter().filter_map(pick);
    let first = report.since_ms.or(covered(|record| record.first_ms).min());
    let last = report.until_ms.or(covered(|record| record.last_ms).max());
    let when = |ms: Option<u64>| {
        ms.and_then(|ms| i64::try_from(ms).ok())
            .map_or_else(|| "?".to_owned(), |ms| report.date(ms))
    };
    let zone = report.utc_offset_minutes;
    let sign = if zone < 0 { '-' } else { '+' };
    let zone = zone.unsigned_abs();
    line(
        out,
        format_args!(
            "yebisu-bell report, {} to {} (UTC{sign}{:02}:{:02})",
            when(first),
            when(last),
            zone / 60,
            zone % 60
        ),
    );
    if report.includes_tests {
        line(
            out,
            format_args!("INCLUDES TESTS: this is not a result of real use."),
        );
    }
    line(
        out,
        format_args!(
            "{} questions; left out: {} from ask-test, {} from the test runner",
            report.questions, report.excluded.test, report.excluded.trial
        ),
    );
    if report.without_device > 0 {
        line(
            out,
            format_args!(
                "{} of them were asked while no device was paired",
                report.without_device
            ),
        );
    }
    line(
        out,
        format_args!(
            "Times count from the moment the agent began to wait. Arrived means within {}.",
            length(report.limit_ms)
        ),
    );
}

fn wrong(out: &mut String, report: &Report, audit: &Audit) {
    title(out, "Answers that reached a wrong or closed question");
    line(
        out,
        format_args!(
            "  {} of {} accepted answers{}",
            audit.wrong,
            audit.checked,
            if audit.unproven > 0 {
                format!("; {} more cannot be excluded", audit.unproven)
            } else {
                String::new()
            }
        ),
    );
    if !audit.complete {
        line(
            out,
            format_args!("  The records are not complete, so this is not proof. See Records."),
        );
    }
    for found in &audit.found {
        let request = found.request.map_or_else(String::new, |request| {
            format!(", request {}", short(&request))
        });
        line(
            out,
            format_args!(
                "  {}: {}{} ({} line {}, question {}{request})",
                i64::try_from(found.at_ms).map_or_else(|_| "?".to_owned(), |ms| report.date(ms)),
                broken(found.broken),
                if found.certain { "" } else { "?" },
                found.record,
                found.seq,
                found.question,
            ),
        );
    }
}

fn notices(out: &mut String, report: &Report) {
    title(out, "Notices");
    let mut table = Table::new(&[
        "",
        "needed",
        "arrived",
        "late",
        "twice",
        "never",
        "uncertain",
        "not needed",
    ]);
    let notices = &report.totals.notices;
    let mut tallies = vec![("at least one device".to_owned(), &notices.by_question)];
    for group in &notices.by_kind {
        let devices = notices.by_device.iter();
        // With a single device of a kind this would only repeat its line.
        if devices.filter(|device| device.kind == group.kind).count() > 1 {
            tallies.push((format!("every {}", group.kind), &group.tally));
        }
    }
    for group in &notices.by_device {
        tallies.push((named(&group.kind, group.device.as_ref()), &group.tally));
    }
    for (name, tally) in &tallies {
        let counts = [
            tally.share.of,
            tally.arrived,
            tally.late,
            tally.twice,
            tally.never,
            tally.uncertain,
            tally.not_needed,
        ];
        let mut cells = vec![name.clone()];
        cells.extend(counts.map(|count| count.to_string()));
        table.push(cells);
    }
    table.print(out);
    for (name, tally) in &tallies {
        line(out, format_args!("  {name}: {}", arrived(tally)));
    }
    if notices.mirroring > 0 {
        line(
            out,
            format_args!(
                "  {} watch(es) show the notices of the iPhone; that cannot be measured.",
                notices.mirroring
            ),
        );
    }
}

fn arrived(tally: &Tally) -> String {
    let mut text = format!("arrived {}", share(&tally.share));
    if tally.unsettled > 0 {
        let _ = write!(
            text,
            "; {} may still change when the device reports",
            tally.unsettled
        );
    }
    text
}

fn share(share: &Share) -> String {
    let counts = format!("{} of {}", share.count, share.of);
    let (Some(low), Some(high)) = (share.low_percent, share.high_percent) else {
        return counts;
    };
    match share.percent {
        Some(percent) => {
            format!("{percent:.1} % ({counts}), 95 % interval {low:.1} to {high:.1} %")
        }
        None => format!("{counts}, 95 % interval {low:.0} to {high:.0} %"),
    }
}

fn times(out: &mut String, report: &Report) {
    title(out, "Times");
    let totals = &report.totals;
    let mut table = Table::new(&[
        "",
        "measured",
        "median",
        "90th",
        "95th",
        "longest",
        "not measured",
    ]);
    let named: [(&str, &Times); 5] = [
        ("wait to first notice", &totals.wait_to_first_notice),
        ("wait to every notice", &totals.wait_to_notice),
        ("press to decision", &totals.press_to_decision),
        ("press to resume", &totals.press_to_resume),
        ("wait to resume", &totals.wait_to_resume),
    ];
    for (name, times) in named {
        let cell = |ms: Option<i64>| ms.map_or_else(|| NOTHING.to_owned(), length);
        table.push(vec![
            name.to_owned(),
            times.measured.to_string(),
            cell(times.median_ms),
            cell(times.p90_ms),
            cell(times.p95_ms),
            cell(times.max_ms),
            (times.missing.saturating_add(times.unsure)).to_string(),
        ]);
    }
    table.print(out);
}

fn answers(out: &mut String, report: &Report) {
    title(out, "Answers");
    let answers = &report.totals.answers;
    for surface in &answers.surfaces {
        let (count, of) = (surface.share.count, surface.share.of);
        let share = match surface.share.percent {
            Some(percent) if of >= FEW => format!("{percent:.1} % ({count} of {of})"),
            _ => format!("{count} of {of}"),
        };
        line(out, format_args!("  answered on {}: {share}", surface.name));
    }
    let ends = &answers.ends;
    line(
        out,
        format_args!(
            "  ended by: device {}, terminal {}, expiry {}, agent gone {}, no room {}, program stopped {}, still open {}",
            ends.device,
            ends.terminal,
            ends.expiry,
            ends.agent_gone,
            ends.no_room,
            ends.program,
            ends.open
        ),
    );
    line(
        out,
        format_args!(
            "  taken by the agent {}, begun but nobody named {}, terminal was faster {}, end unknown {}, not recorded {}",
            answers.applied, answers.started, answers.lost, answers.unknown, answers.unfinished
        ),
    );
    let refused = &answers.refused;
    line(
        out,
        format_args!(
            "  refused because too late: {} (answered {}, at the terminal {}, expired {}, withdrawn {}, unknown {})",
            refused.late,
            refused.answered,
            refused.answered_at_terminal,
            refused.expired,
            refused.withdrawn,
            refused.unknown_question
        ),
    );
    line(
        out,
        format_args!(
            "  refused otherwise: changed {}, not offered {}, needs more trust {}, unauthorized {}, malformed {}, host unreachable {}",
            refused.changed,
            refused.not_offered,
            refused.needs_more_trust,
            refused.unauthorized,
            refused.malformed,
            refused.host_unreachable
        ),
    );
}

fn records(out: &mut String, report: &Report) {
    title(out, "Records");
    for record in &report.records {
        let renumbered = if record.renumbered > 0 {
            format!(", numbering started over {} times", record.renumbered)
        } else {
            String::new()
        };
        line(
            out,
            format_args!(
                "  {}{}: {} lines, {}; {} starts, {} after a crash, not running for up to {}; {} gaps{renumbered}",
                record.name,
                if record.hub { " (hub)" } else { "" },
                record.lines,
                if record.whole { "whole" } else { "DAMAGED" },
                record.starts,
                record.crashes,
                length(i64::try_from(record.stopped_ms).unwrap_or(i64::MAX)),
                record.gaps,
            ),
        );
    }
    for held in &report.faults {
        line(out, format_args!("  ! {}", fault(held)));
    }
}

fn rows(out: &mut String, report: &Report) {
    title(out, "One by one");
    let mut table = Table::new(&[
        "asked",
        "device",
        "kind",
        "sent",
        "apple",
        "notice",
        "got",
        "class",
        "shown",
        "pressed",
        "at host",
        "decided",
        "outcome",
        "handed",
        "resumed",
        "ended",
        "question",
        "agent on host",
    ]);
    for row in &report.rows {
        table.push(cells(report, row));
        if let Some(reason) = row.reason {
            let later = if row.settled { "" } else { " (so far)" };
            table.note(format!("{}{later}", why(reason, row)));
        }
    }
    if report.rows.is_empty() {
        line(out, format_args!("  no questions"));
    } else {
        table.print(out);
    }
}

fn cells(report: &Report, row: &Row) -> Vec<String> {
    let after =
        |span: Option<Span>| span.map_or_else(|| NOTHING.to_owned(), |span| length(span.ms));
    let word = |word: Option<&str>| word.unwrap_or(NOTHING).to_owned();
    vec![
        report.date(row.asked_ms),
        named(&row.device_kind, Some(&row.device)),
        row.kind.clone(),
        after(row.sent),
        word(row.apple.map(apple)),
        row.notice.map_or_else(|| NOTHING.to_owned(), measured),
        format!("{}/{}", row.received, row.pushes),
        class(row.class).to_owned(),
        after(row.shown),
        after(row.pressed),
        after(row.answer_received),
        after(row.decided),
        row.outcome
            .map_or_else(|| NOTHING.to_owned(), |held| decision(held, row.proved)),
        after(row.handed_over),
        after(row.resumed),
        row.ended.map_or_else(
            || "open".to_owned(),
            |end| format!("{} {}", ended(end.by), length(end.after.ms)),
        ),
        short(&row.question),
        format!("{} on {}", row.agent, row.host_name),
    ]
}

impl Report {
    /// `YYYY-MM-DD hh:mm:ss` in the report's offset.
    fn date(&self, ms: i64) -> String {
        let local = ms.saturating_add(i64::from(self.utc_offset_minutes) * 60_000);
        let (year, month, day) = civil(local.div_euclid(DAY_MS));
        let second = local.rem_euclid(DAY_MS) / 1_000;
        format!(
            "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}",
            second / 3_600,
            second / 60 % 60,
            second % 60
        )
    }
}

fn named(kind: &str, device: Option<&DeviceId>) -> String {
    device.map_or_else(
        || kind.to_owned(),
        |device| {
            let id: String = short(device).chars().take(4).collect();
            format!("{kind} {id}")
        },
    )
}

fn title(out: &mut String, title: &str) {
    line(out, format_args!("\n{title}"));
}

fn line(out: &mut String, text: std::fmt::Arguments<'_>) {
    // Writing to a String cannot fail.
    let _ = writeln!(out, "{text}");
}

/// Columns as wide as their widest cell. The last one is not padded, because
/// it holds names whose width in a terminal is not known here.
struct Table {
    rows: Vec<(Vec<String>, Option<String>)>,
}

impl Table {
    fn new(head: &[&str]) -> Self {
        let head = head.iter().map(|cell| (*cell).to_owned()).collect();
        Self {
            rows: vec![(head, None)],
        }
    }

    fn push(&mut self, cells: Vec<String>) {
        self.rows.push((cells, None));
    }

    /// A line of its own below the row added last.
    fn note(&mut self, note: String) {
        if let Some((_, held)) = self.rows.last_mut() {
            *held = Some(note);
        }
    }

    fn print(&self, out: &mut String) {
        let columns = self.rows.first().map_or(0, |(head, _)| head.len());
        let widths: Vec<usize> = (0..columns)
            .map(|column| {
                let cells = self.rows.iter().filter_map(|(row, _)| row.get(column));
                cells.map(|cell| cell.chars().count()).max().unwrap_or(0)
            })
            .collect();
        for (row, note) in &self.rows {
            let mut text = String::from(" ");
            for (cell, width) in row.iter().zip(&widths) {
                let _ = write!(text, " {cell:<width$} ");
            }
            line(out, format_args!("{}", text.trim_end()));
            if let Some(note) = note {
                line(out, format_args!("      {note}"));
            }
        }
    }
}
