//! Keeps a report small enough to be the first thing that arrives in the
//! morning. Words get shorter before anything goes, and what needs the reader
//! goes last.

use super::{Fact, FullReport, Outcome, Report, Row, check::supports, lanes, words};

/// Bytes of a report as JSON: what thirty terminals have to tell, and less than a
/// second on a slow line in the morning.
const MAX_BYTES: usize = 120 << 10;
/// Terminals of a gap, and helpers of a supervisor, that are listed.
const MANY: usize = 40;
const FEW: usize = 4;

/// Shortens what is long until the report is small: first the quotes, of which a
/// beginning proves as much, and the timeline, then the statements after the first
/// ones and what is told beside the rows.
pub(super) fn fit(report: &mut FullReport) {
    let steps: [(usize, usize, usize, usize); 6] = [
        (32, 64, usize::MAX, 64),
        (32, 64, 8, 32),
        (20, 60, 6, 16),
        (12, 60, 4, 8),
        (8, 50, 3, 4),
        (4, 40, 1, 1),
    ];
    for (spans, quote, facts, beside) in steps {
        if is_small(report) {
            return;
        }
        for one in &mut report.beside.repositories {
            // The newest stay, and all are counted.
            let old = one.commits.len().saturating_sub(beside);
            one.commits.drain(..old);
            one.changed.truncate(beside);
            one.tags.truncate(beside);
        }
        // A repository without its commits is a line, and a record says least.
        let gone = cut(&mut report.beside.repositories, MANY.max(beside))
            + cut(&mut report.beside.unread, beside)
            + cut(&mut report.beside.answered, 2 * beside)
            + cut(&mut report.beside.records, 2 * beside);
        report.beside.omitted_beside = report.beside.omitted_beside.saturating_add(gone);
        for lane in &mut report.lanes {
            lane.spans = lanes::abridged(&lane.spans, spans);
        }
        // What needs nobody gets short before what somebody has to read.
        for needed in [false, true] {
            let over = |row: &Row| matches!(row.outcome, Outcome::Finished | Outcome::Ended);
            for row in report.rows.iter_mut().filter(|row| over(row) != needed) {
                shorten_row(row, quote, facts);
            }
            if is_small(report) {
                return;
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
    let Report { rows, lanes, .. } = &mut report.report;
    let named = |uid| rows.iter().any(|row| row.uid == uid);
    let (with, without): (Vec<_>, Vec<_>) = std::mem::take(lanes)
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

fn shorten_row(row: &mut Row, quote: usize, facts: usize) {
    let gone = row.facts.split_off(row.facts.len().min(facts));
    let kept = row.facts.iter_mut().map(|one| &mut one.fact);
    count_again(kept, gone.iter().map(|one| &one.fact));
    for statement in &mut row.facts {
        let words = &mut statement.evidence.quote;
        let short = words::clip(words, quote);
        // The part that proves the statement stays.
        if supports(&statement.fact, short) {
            words.truncate(short.len());
        }
    }
}

/// Leaves the first `most` of a list, and says how many went.
fn cut<T>(list: &mut Vec<T>, most: usize) -> u32 {
    let gone = list.len().saturating_sub(most);
    list.truncate(most);
    u32::try_from(gone).unwrap_or(u32::MAX)
}

/// Of closing words that go, the last ones that stay tell the number.
pub(super) fn count_again<'a>(
    kept: impl DoubleEndedIterator<Item = &'a mut Fact>,
    gone: impl Iterator<Item = &'a Fact>,
) {
    let said = |fact: &Fact| match fact {
        Fact::Said { text } => Some(1 + words::without_more(text).1),
        _ => None,
    };
    let lost: usize = gone.filter_map(said).sum();
    let last = kept.rev().find(|fact| said(fact).is_some());
    if let Some(Fact::Said { text }) = last.filter(|_| lost > 0) {
        let (words, left) = words::without_more(text);
        *text = words::with_more(words, left + lost);
    }
}

/// Takes things away until the report is small or `less` finds nothing more.
/// Rows that go are counted.
fn shorten(report: &mut FullReport, less: impl Fn(&mut FullReport) -> usize) {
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

fn is_small(report: &FullReport) -> bool {
    serde_json::to_vec(report).is_ok_and(|json| json.len() <= MAX_BYTES)
}

#[cfg(test)]
#[path = "fit_tests.rs"]
mod tests;
