//! What a forgotten terminal leaves in places other than its own files: the
//! memory of the search, its last answer, and the host's report, which quotes
//! what was on the screens.
use super::{
    shared::{Shared, lock},
    store::Store,
};
use crate::Result;
use std::{collections::BTreeSet, sync::Arc};
use yebisu_recall::{
    model::{HostId, TerminalUid},
    report::{Beside, Counts, Fact, FullReport, Lane, Outcome, Row},
};

/// The report without some terminals; `None` when it says nothing of them.
///
/// A folder is in a report only because a terminal of the night was in it, so it
/// goes with the last of them, as in the report that the host makes next.
pub(super) fn without(full: &FullReport, gone: &BTreeSet<TerminalUid>) -> Option<FullReport> {
    if gone.is_empty() {
        return None;
    }
    let mut rest = full.clone();
    let stays = |uid: &TerminalUid| !gone.contains(uid);
    let FullReport { report, beside } = &mut rest;
    for row in report.rows.iter().filter(|row| !stays(&row.uid)) {
        uncount(&mut report.counts, row);
    }
    report.rows.retain(|row| stays(&row.uid));
    let names = only_of(&report.lanes, gone);
    for row in &mut report.rows {
        row.under = row.under.filter(stays);
        for one in &mut row.facts {
            if let Fact::Unwatched { helpers, .. } = &mut one.fact {
                helpers.retain(|name| !names.contains(name));
            }
        }
    }
    // A task of which nothing can be shown any more is not in a report.
    report.rows.retain_mut(|row| {
        let all = row.facts.len();
        row.facts.retain(|one| stays(&one.evidence.place.uid));
        let bare = row.facts.is_empty() && all > 0;
        if bare {
            uncount(&mut report.counts, row);
        }
        !bare
    });
    let lanes = report.lanes.len();
    report.lanes.retain(|lane| stays(&lane.uid));
    for lane in &mut report.lanes {
        lane.under = lane.under.filter(stays);
    }
    let fewer = u32::try_from(lanes - report.lanes.len()).unwrap_or(u32::MAX);
    report.counts.terminals = report.counts.terminals.saturating_sub(fewer);
    // Without any terminal a gap would be the whole host's.
    report.missing.retain_mut(|missing| {
        let whole = missing.uids.is_empty();
        missing.uids.retain(stays);
        whole || !missing.uids.is_empty()
    });
    report.supervisors.retain(|one| stays(&one.uid));
    for supervisor in &mut report.supervisors {
        supervisor.helpers.retain(stays);
    }
    leave_out(beside, &mut report.counts, stays);
    if rest == *full {
        return None;
    }
    // Nobody can tell whose folder it was.
    for one in &mut rest.beside.unread {
        one.folder.clear();
    }
    Some(rest)
}

/// What only the forgotten ones among these are called.
fn only_of(lanes: &[Lane], gone: &BTreeSet<TerminalUid>) -> BTreeSet<String> {
    let (out, stay): (Vec<&Lane>, Vec<&Lane>) =
        lanes.iter().partition(|lane| gone.contains(&lane.uid));
    let names = out.into_iter().map(|lane| &lane.terminal);
    names
        .filter(|name| stay.iter().all(|lane| lane.terminal != **name))
        .cloned()
        .collect()
}

/// The same for what stands beside the rows. A commit that stays counts for
/// nobody, as for the host.
fn leave_out(beside: &mut Beside, counts: &mut Counts, stays: impl Fn(&TerminalUid) -> bool) {
    beside.repositories.retain(|one| {
        let mut makers = one.commits.iter().filter_map(|commit| commit.by.as_ref());
        let goes =
            !one.terminals.is_empty() && !one.terminals.iter().any(&stays) && !makers.any(&stays);
        if goes {
            let alone = one.commits.iter().filter(|commit| commit.by.is_none());
            let alone = u32::try_from(alone.count()).unwrap_or(u32::MAX);
            counts.commits = counts.commits.saturating_sub(alone);
        }
        !goes
    });
    let commits = beside.repositories.iter().flat_map(|one| &one.commits);
    let orphans = commits.filter(|one| one.by.as_ref().is_some_and(|by| !stays(by)));
    let orphans = u32::try_from(orphans.count()).unwrap_or(u32::MAX);
    counts.commits = counts.commits.saturating_add(orphans);
    beside.leave_out(&stays);
    beside.answered.retain(|one| stays(&one.evidence.place.uid));
    // A session's record can be forgotten, too.
    beside.records.retain(|one| stays(&one.record));
}

/// Takes a row out of the headline.
fn uncount(counts: &mut Counts, row: &Row) {
    let of = match row.outcome {
        Outcome::Unwatched => &mut counts.unwatched,
        Outcome::Waits => &mut counts.waits,
        Outcome::Failed => &mut counts.failed,
        Outcome::Stopped => &mut counts.stopped,
        Outcome::Ended => &mut counts.ended,
        Outcome::Finished => &mut counts.finished,
        // One whose recording stopped is among `unknown`, not `working`.
        Outcome::Working if row.unknown_since.is_some() => &mut counts.unknown,
        Outcome::Working => &mut counts.working,
        Outcome::Other => return,
    };
    *of = of.saturating_sub(1);
    counts.commits = counts.commits.saturating_sub(row.commits);
    counts.pull_requests = counts.pull_requests.saturating_sub(row.pull_requests);
}

impl Shared {
    /// Something left the store. Nothing of a forgotten terminal stays in memory
    /// or in the last report, nor in that report of those that are `lost`: a host
    /// whose list began anew no longer names them, forgotten or not.
    pub(super) fn forget(&self, store: &Store, id: HostId, lost: &[TerminalUid]) -> Result<()> {
        self.hunt.forget(self, store);
        let gone = store.with(id, |shelf| shelf.catalog.forgotten.clone());
        let mut gone = gone.unwrap_or_default();
        gone.extend(lost);
        let changed = {
            let mut reports = lock(&self.reports);
            reports.get_mut(&id).and_then(|(at, report)| {
                *report = Arc::new(without(report, &gone)?);
                Some((*at, Arc::clone(report)))
            })
        };
        if let Some((at, report)) = changed {
            keep(store, id, at, &report)?;
            self.touch();
        }
        Ok(())
    }
}

/// Writes a report down that lost something since it was received.
pub(super) fn keep(
    store: &Store,
    id: HostId,
    at: yebisu_recall::model::Moment,
    report: &FullReport,
) -> Result<()> {
    let json = serde_json::to_vec(report)
        .map_err(|_| crate::Error::from(yebisu_recall::Error::Invalid("report")))?;
    store.save_report(id, at, &json)
}

#[cfg(test)]
#[path = "forgotten_tests.rs"]
mod tests;
