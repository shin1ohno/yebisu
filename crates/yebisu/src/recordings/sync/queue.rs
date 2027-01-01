//! What is fetched without being asked for, and in which order: the search
//! index, newest first, then the replay that the report points at, then the rest
//! of the last night.
use crate::recordings::store::{Shelf, catalog::Terminal};
use std::collections::{BTreeMap, BTreeSet};
use yebisu_recall::{
    model::{Moment, TerminalUid},
    report::FullReport,
    sync::FileName,
};

/// Replay that is fetched before anybody opens it, back from the host's now:
/// from the evening on, in the morning.
const NIGHT_MS: u64 = 24 * 3600 * 1000;

/// The files to fetch now, the first one last.
pub(super) fn plan(
    shelf: &Shelf,
    report: Option<&FullReport>,
    now: Moment,
    skip: &BTreeSet<FileName>,
) -> Vec<FileName> {
    let since = Moment(now.0.saturating_sub(NIGHT_MS));
    let mut shown: BTreeMap<TerminalUid, Vec<Moment>> = BTreeMap::new();
    let rows = report.iter().flat_map(|report| &report.rows);
    let facts = rows.flat_map(|row| &row.facts).map(|fact| &fact.evidence);
    let waits = report.iter().flat_map(|report| &report.beside.answered);
    for evidence in facts.chain(waits.map(|wait| &wait.evidence)) {
        let place = evidence.place;
        shown.entry(place.uid).or_default().push(place.at);
    }
    let mut files: Vec<((u8, Moment), FileName)> = Vec::new();
    for (name, item) in shelf.catalog.items() {
        // The host has a merged file no longer, whatever a kill left of it here.
        if !item.is_wanted() || skip.contains(&name) || shelf.catalog.is_merged(&name) {
            continue;
        }
        let rank = match &name {
            FileName::Index { .. } => 2,
            FileName::Segment { uid, .. } => {
                let shown = shown.get(uid);
                let proves = shown
                    .is_some_and(|shown| shown.iter().any(|at| item.from <= *at && *at <= item.to));
                match proves {
                    true => 1,
                    false if item.to >= since => 0,
                    false => continue,
                }
            }
        };
        files.push(((rank, item.to), name));
    }
    files.sort_unstable();
    files.into_iter().map(|(_, name)| name).collect()
}

/// The segment that somebody who stands at `at` needs next: the one there, then
/// those after it, then back from there.
pub(super) fn opened(
    terminal: &Terminal,
    uid: TerminalUid,
    at: Option<Moment>,
    skip: &BTreeSet<FileName>,
) -> Option<FileName> {
    let mut missing = terminal.segments.iter().filter(|(index, item)| {
        let name = FileName::Segment {
            uid,
            index: **index,
        };
        item.is_wanted() && !skip.contains(&name)
    });
    let index = match at {
        Some(at) => {
            let after = missing.clone().find(|(_, item)| item.to >= at);
            after.or_else(|| missing.next_back())
        }
        // Nobody said where: the end, as the player opens it.
        None => missing.next_back(),
    };
    index.map(|(index, _)| FileName::Segment { uid, index: *index })
}

#[cfg(test)]
#[path = "queue_tests.rs"]
mod tests;
