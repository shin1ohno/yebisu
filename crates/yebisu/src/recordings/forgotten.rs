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
    report::{Counts, Outcome, Report, Row},
};

/// The report without some terminals; `None` when it says nothing of them.
pub(super) fn without(report: &Report, gone: &BTreeSet<TerminalUid>) -> Option<Report> {
    let mut uids = report.rows.iter().map(|row| row.uid);
    let in_rows = uids.any(|uid| gone.contains(&uid));
    let mut facts = report.rows.iter().flat_map(|row| &row.facts);
    let in_facts = facts.any(|one| gone.contains(&one.evidence.place.uid));
    let in_lanes = report.lanes.iter().any(|lane| gone.contains(&lane.uid));
    if !(in_rows || in_facts || in_lanes) {
        return None;
    }
    let mut rest = report.clone();
    let stays = |uid: &TerminalUid| !gone.contains(uid);
    for row in rest.rows.iter().filter(|row| !stays(&row.uid)) {
        uncount(&mut rest.counts, row);
    }
    rest.rows.retain(|row| stays(&row.uid));
    for row in &mut rest.rows {
        row.under = row.under.filter(stays);
        row.facts.retain(|one| stays(&one.evidence.place.uid));
    }
    // A task of which nothing can be shown any more is not in a report.
    let bare = |row: &&Row| row.facts.is_empty();
    for row in rest.rows.iter().filter(bare) {
        uncount(&mut rest.counts, row);
    }
    rest.rows.retain(|row| !row.facts.is_empty());
    let lanes = rest.lanes.len();
    rest.lanes.retain(|lane| stays(&lane.uid));
    for lane in &mut rest.lanes {
        lane.under = lane.under.filter(stays);
    }
    let fewer = u32::try_from(lanes - rest.lanes.len()).unwrap_or(u32::MAX);
    rest.counts.terminals = rest.counts.terminals.saturating_sub(fewer);
    for missing in &mut rest.missing {
        missing.uids.retain(stays);
    }
    rest.supervisors.retain(|one| stays(&one.uid));
    for supervisor in &mut rest.supervisors {
        supervisor.helpers.retain(stays);
    }
    Some(rest)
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
    report: &Report,
) -> Result<()> {
    let json = serde_json::to_vec(report)
        .map_err(|_| crate::Error::from(yebisu_recall::Error::Invalid("report")))?;
    store.save_report(id, at, &json)
}

#[cfg(test)]
#[path = "forgotten_tests.rs"]
mod tests;
