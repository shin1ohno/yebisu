//! Agents that other agents started (`kin::Fact::parent`).
//!
//! A helper in a tab of its own is an agent like any other. One in no tab
//! works for the agent that started it: it counts in that agent's space
//! (`terminals::placed_all`), and that agent is not finished while the helper
//! works or waits.
use super::{CoreStatus, core_status_to_sidebar};
use crate::{
    core::kin::{self, Facts},
    shell::{sidebar::terminals::Place, sidebar_status::SidebarStatus},
};
use std::collections::{BTreeSet, HashSet};

/// The terminals that wait for a helper in no tab: each one above it, up to
/// the first that has a tab. `placed` is where each of `statuses` counts.
pub(super) fn waited_for(
    statuses: &[CoreStatus],
    placed: &[Option<(Place, bool)>],
    facts: &Facts,
) -> BTreeSet<String> {
    let in_tab = statuses
        .iter()
        .zip(placed)
        .filter(|(_, place)| matches!(place, Some((_, true))))
        .map(|(entry, _)| entry.address.as_str())
        .collect::<HashSet<_>>();
    let mut waiting = BTreeSet::new();
    for entry in statuses {
        let busy = matches!(
            core_status_to_sidebar(Some(entry)),
            SidebarStatus::Working | SidebarStatus::NeedsYou
        );
        if !busy || in_tab.contains(entry.address.as_str()) {
            continue;
        }
        for parent in kin::leaders(facts, &entry.address) {
            waiting.insert(parent.to_owned());
            if in_tab.contains(parent) {
                break;
            }
        }
    }
    waiting
}

/// The status of `entry` with its helpers: its turn may be over, its work is
/// not while one of `waiting`'s helpers goes on. A helper that needs the
/// person says so in its own row, so nothing is counted twice.
pub(super) fn status_of(
    own: SidebarStatus,
    waiting: &BTreeSet<String>,
    entry: &CoreStatus,
) -> SidebarStatus {
    match own {
        SidebarStatus::Done
        | SidebarStatus::Background
        | SidebarStatus::Idle
        | SidebarStatus::Unknown
            if waiting.contains(&entry.address) =>
        {
            SidebarStatus::Working
        }
        own => own,
    }
}
