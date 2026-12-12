//! Pin ownership (C1.3, invariant P): every name in `ssh/known_hosts` that
//! holds pins is the pin name of at least one saved host. Pure functions;
//! `hosts/commit.rs` acts on them.
use super::{
    SavedHosts,
    mutants::{Mutant, mutated},
    routes,
};
use herdr_ssh::{PinName, Target};
use std::collections::BTreeSet;

/// The names a write of `target` leaves without an owner: `target`'s old pin
/// name and its own name, less every pin name still saved afterwards.
pub(crate) fn orphaned(before: &SavedHosts, after: &SavedHosts, target: &str) -> BTreeSet<PinName> {
    let mut candidates = BTreeSet::new();
    if before.targets.iter().any(|saved| saved == target)
        && let Ok(name) = routes::pin_name(before, target)
    {
        candidates.insert(name);
    }
    if !mutated(Mutant::NoOwnName)
        && let Ok(own) = Target::parse(target)
    {
        candidates.insert(own.pin_name());
    }
    if !mutated(Mutant::NoOwnerCheck) {
        for saved in &after.targets {
            if let Ok(name) = routes::pin_name(after, saved) {
                candidates.remove(&name);
            }
        }
    }
    candidates
}

/// The saved targets whose pin name is `name`, in list order.
pub(crate) fn owners<'a>(saved: &'a SavedHosts, name: &PinName) -> Vec<&'a str> {
    saved
        .targets
        .iter()
        .filter(|target| routes::pin_name(saved, target).is_ok_and(|own| &own == name))
        .map(String::as_str)
        .collect()
}
