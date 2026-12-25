//! Keeps a report small enough to be the first thing that arrives in the
//! morning. Words get shorter before anything goes, and what needs the reader
//! goes last.

use super::{Outcome, Report, Row, check::supports, lanes, words};

/// Bytes of a report as JSON; the rest of the first reply in the morning.
const MAX_BYTES: usize = 60 << 10;
/// Terminals of a gap, and helpers of a supervisor, that are listed.
const MANY: usize = 40;
const FEW: usize = 4;

/// Shortens what is long until the report is small: first the timeline, then
/// the quotes, then the statements after the first ones.
pub(super) fn fit(report: &mut Report) {
    let steps: [(usize, usize, usize); 5] = [
        (32, 160, 6),
        (20, 120, 5),
        (12, 90, 4),
        (8, 60, 3),
        (4, 40, 1),
    ];
    for (spans, quote, facts) in steps {
        if is_small(report) {
            return;
        }
        for lane in &mut report.lanes {
            lane.spans = lanes::abridged(&lane.spans, spans);
        }
        for row in &mut report.rows {
            row.facts.truncate(facts);
            for statement in &mut row.facts {
                let words = &mut statement.evidence.quote;
                let short = words::clip(words, quote);
                // The part that proves the statement stays.
                if supports(&statement.fact, short) {
                    words.truncate(short.len());
                }
            }
        }
    }
    // Far more terminals than any night should have.
    for most in [MANY, FEW] {
        for missing in &mut report.missing {
            if missing.uids.len() > most {
                missing.uids.clear();
            }
        }
        for supervisor in &mut report.supervisors {
            supervisor.helpers.truncate(most);
        }
        if is_small(report) {
            return;
        }
    }
    let rows = &report.rows;
    let named = |uid| rows.iter().any(|row| row.uid == uid);
    let (with, without): (Vec<_>, Vec<_>) = std::mem::take(&mut report.lanes)
        .into_iter()
        .partition(|lane| named(lane.uid));
    // Lanes of terminals with a row come first, so the others go first.
    report.lanes = with.into_iter().chain(without).collect();
    // What needs nobody goes first, a few of each kind last; the rows that
    // somebody has to read go only when nothing else is left.
    let over = |row: &Row| matches!(row.outcome, Outcome::Finished | Outcome::Ended);
    for keep in [MANY, 0] {
        shorten(report, |report| drop_last(&mut report.rows, keep, over));
        shorten(report, |report| {
            drop_last(&mut report.lanes, keep, |_| true)
        });
        shorten(report, |report| {
            drop_last(&mut report.supervisors, keep, |_| true)
        });
    }
    for outcomes in [
        &[Outcome::Working, Outcome::Other][..],
        &[Outcome::Stopped],
        &[Outcome::Failed],
        &[Outcome::Waits],
        &[Outcome::Unwatched],
    ] {
        shorten(report, |report| {
            drop_last(&mut report.rows, 0, |row| outcomes.contains(&row.outcome))
        });
    }
}

/// Takes things away until the report is small or `less` finds nothing more.
/// Rows that go are counted.
fn shorten(report: &mut Report, less: impl Fn(&mut Report) -> usize) {
    while !is_small(report) {
        let rows = report.rows.len();
        if less(report) == 0 {
            return;
        }
        let gone = u32::try_from(rows - report.rows.len()).unwrap_or(u32::MAX);
        report.omitted = report.omitted.saturating_add(gone);
    }
}

/// Removes an eighth of those that may go, from the end, but leaves `keep` of
/// them, and says how many went.
fn drop_last<T>(list: &mut Vec<T>, keep: usize, may_go: impl Fn(&T) -> bool) -> usize {
    let all = list.iter().filter(|one| may_go(one)).count();
    let kept = (all - all.div_ceil(8)).max(keep.min(all));
    let mut seen = 0;
    list.retain(|one| {
        let keep = !may_go(one) || seen < kept;
        seen += usize::from(may_go(one));
        keep
    });
    all - kept
}

fn is_small(report: &Report) -> bool {
    serde_json::to_vec(report).is_ok_and(|json| json.len() <= MAX_BYTES)
}

#[cfg(test)]
#[path = "fit_tests.rs"]
mod tests;
