//! What each jump must let this iPad open (C1.5): for every route through a
//! jump, the next host of that route. The Hosts sheet (U1) turns each set
//! into the jump's `authorized_keys` line with `jump_line`.
use super::{SavedHosts, routes};
use herdr_ssh::{PermitOpen, PermitSet, Target};
use std::collections::{BTreeMap, BTreeSet};

/// Each jump target's set of next hops, over every saved route through it.
/// A host whose route is invalid adds nothing. Pass the saved hosts with the
/// pending route (`routes::pending_after`) to show the lines a save needs.
#[cfg_attr(
    not(all(test, not(target_os = "ios"))),
    allow(dead_code, reason = "the U1 Hosts sheet shows the jump lines")
)]
pub(crate) fn next_hops(saved: &SavedHosts) -> BTreeMap<String, PermitSet> {
    let mut sets: BTreeMap<String, BTreeSet<PermitOpen>> = BTreeMap::new();
    for host in &saved.targets {
        let (Ok(hops), Ok(destination)) = (routes::chain(saved, host), Target::parse(host)) else {
            continue;
        };
        for (index, jump) in hops.iter().enumerate() {
            let next = match hops.get(index + 1) {
                Some(next) => Target::parse(next),
                None => Ok(destination.clone()),
            };
            if let Ok(next) = next {
                sets.entry(jump.clone())
                    .or_default()
                    .insert(PermitOpen::to(&next));
            }
        }
    }
    sets.into_iter()
        .filter_map(|(jump, set)| PermitSet::new(set).map(|set| (jump, set)))
        .collect()
}
