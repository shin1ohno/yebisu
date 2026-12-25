//! Routes of the saved hosts (C1.2): each host's chain of jumps, its pin
//! name, the invariants every saved route keeps, and the table published to
//! the SDK, which every dial of a saved host resolves through.
use super::{
    SavedHosts,
    mutants::{Mutant, mutated},
    ssh_options::SshOptions,
};
use crate::{Error, Result};
use herdr_ssh::{HostKey, MAX_JUMPS, PinName, Pins, Target};
use sheprd_client::ssh::{Hop, RouteSpec};
use std::collections::BTreeSet;

/// Why a set of saved hosts has an invalid route. Each names the target
/// whose route breaks, which may be another host than the one being saved.
#[derive(Debug, thiserror::Error)]
pub enum RouteError {
    #[error("{target}'s jump {jump} is not a saved host.")]
    UnknownJump { target: String, jump: String },
    #[error("Saving this would make {target}'s route go round in a loop.")]
    Cycle { target: String },
    #[error("Saving this would make {target}'s route longer than 3 jumps; the limit is 3.")]
    TooManyJumps { target: String },
    #[error("Saving this would make {target}'s route repeat a host.")]
    Repeat { target: String },
    #[error("Saving this would make {target}'s route pass through {target} itself.")]
    SelfJump { target: String },
    #[error("Two hosts in {target}'s route would share the key name {pin_name}.")]
    RepeatPinName { target: String, pin_name: String },
    #[error("{jump} answered with its own key for {target}.")]
    KeyShared { target: String, jump: String },
    #[error("The route is refused: {0}")]
    Spec(herdr_ssh::Error),
}

/// `target`'s pin name: its alias, else its own name. The only pin-name
/// function in yebisu.
pub(crate) fn pin_name(saved: &SavedHosts, target: &str) -> Result<PinName> {
    match alias(saved, target) {
        Some(alias) => Ok(alias.clone()),
        None => Ok(super::parse(target)?.pin_name()),
    }
}

/// Whether two targets are the same host and port, whatever the account.
pub(crate) fn same_address(a: &str, b: &str) -> bool {
    matches!((Target::parse(a), Target::parse(b)),
        (Ok(a), Ok(b)) if a.host == b.host && a.port == b.port)
}

fn alias<'a>(saved: &'a SavedHosts, target: &str) -> Option<&'a PinName> {
    saved
        .ssh_options
        .get(target)
        .and_then(|options| options.host_key_alias.as_ref())
}

/// `pin_name` for a route check.
fn route_pin_name(saved: &SavedHosts, target: &str) -> Result<PinName, RouteError> {
    match alias(saved, target) {
        Some(alias) => Ok(alias.clone()),
        None => Ok(parse(target)?.pin_name()),
    }
}

fn parse(target: &str) -> Result<Target, RouteError> {
    Target::parse(target).map_err(RouteError::Spec)
}

fn jumps<'a>(saved: &'a SavedHosts, target: &str) -> &'a [String] {
    saved
        .ssh_options
        .get(target)
        .map_or(&[], |options| options.jumps.as_slice())
}

/// The jumps before `target`, first contacted first: `[]` for a direct
/// host, else the first jump's own chain followed by `target`'s jumps.
/// Only the first jump's route is followed, as OpenSSH does.
pub(crate) fn chain(saved: &SavedHosts, target: &str) -> Result<Vec<String>, RouteError> {
    let mut followed: Vec<&str> = Vec::new();
    let mut segments: Vec<&[String]> = Vec::new();
    let mut current = target;
    loop {
        if followed.contains(&current) {
            return Err(RouteError::Cycle {
                target: target.to_owned(),
            });
        }
        followed.push(current);
        let hops = jumps(saved, current);
        if let Some(jump) = hops.iter().find(|&jump| !saved.targets.contains(jump)) {
            return Err(RouteError::UnknownJump {
                target: target.to_owned(),
                jump: jump.clone(),
            });
        }
        let Some(first) = hops.first() else {
            break;
        };
        segments.push(hops);
        current = first.as_str();
    }
    Ok(segments
        .iter()
        .rev()
        .flat_map(|hops| hops.iter().cloned())
        .collect())
}

/// Invariants 3-5 by name for `target` with chain `hops`.
fn check_chain(saved: &SavedHosts, target: &str, hops: &[String]) -> Result<(), RouteError> {
    if hops.len() > MAX_JUMPS {
        return Err(RouteError::TooManyJumps {
            target: target.to_owned(),
        });
    }
    let own = parse(target)?;
    let mut seen: Vec<Target> = Vec::new();
    let mut names: Vec<PinName> = Vec::new();
    for host in hops.iter().map(String::as_str).chain([target]) {
        let parsed = parse(host)?;
        if seen
            .iter()
            .any(|earlier| earlier.host == parsed.host && earlier.port == parsed.port)
        {
            return Err(if parsed.host == own.host && parsed.port == own.port {
                RouteError::SelfJump {
                    target: target.to_owned(),
                }
            } else {
                RouteError::Repeat {
                    target: target.to_owned(),
                }
            });
        }
        seen.push(parsed);
        let name = route_pin_name(saved, host)?;
        if names.contains(&name) {
            return Err(RouteError::RepeatPinName {
                target: target.to_owned(),
                pin_name: name.as_str().to_owned(),
            });
        }
        names.push(name);
    }
    Ok(())
}

/// Invariants 1-5 by name for every saved host. Reads no pins.
pub(crate) fn validate(saved: &SavedHosts) -> Result<(), RouteError> {
    for target in &saved.targets {
        let hops = chain(saved, target)?;
        check_chain(saved, target, &hops)?;
    }
    Ok(())
}

/// The key part of invariant 5 for `targets` (F-5): no host's pins share a
/// key with the pins of a jump in its chain.
pub(crate) fn validate_keys(
    saved: &SavedHosts,
    targets: &BTreeSet<String>,
    pins: &dyn Fn(&PinName) -> herdr_ssh::Result<Pins>,
) -> Result<(), RouteError> {
    if mutated(Mutant::NoKeyCheck) {
        return Ok(());
    }
    for target in targets {
        if !saved.targets.contains(target) {
            continue;
        }
        let hops = chain(saved, target)?;
        if hops.is_empty() {
            continue;
        }
        let own = keys(pins(&route_pin_name(saved, target)?).map_err(RouteError::Spec)?);
        if own.is_empty() {
            continue;
        }
        for jump in &hops {
            let theirs = keys(pins(&route_pin_name(saved, jump)?).map_err(RouteError::Spec)?);
            if theirs.iter().any(|key| own.contains(key)) {
                return Err(RouteError::KeyShared {
                    target: target.clone(),
                    jump: jump.clone(),
                });
            }
        }
    }
    Ok(())
}

fn keys(pins: Pins) -> Vec<HostKey> {
    match pins {
        Pins::None => Vec::new(),
        Pins::Keys(keys) => keys,
    }
}

/// `saved` with `target` added if absent and its options replaced (F-9).
pub(crate) fn pending_after(saved: &SavedHosts, target: &str, options: &SshOptions) -> SavedHosts {
    let mut pending = saved.clone();
    if !pending.targets.iter().any(|saved| saved == target) {
        pending.targets.push(target.to_owned());
    }
    if options.is_empty() {
        pending.ssh_options.remove(target);
    } else {
        pending
            .ssh_options
            .insert(target.to_owned(), options.clone());
    }
    pending
}

/// `target`'s route with `options` in place of what is saved for it: its
/// pin name is the pending alias or its own name, and each jump's chain and
/// pin name come from `saved`.
pub(crate) fn spec(
    saved: &SavedHosts,
    target: &str,
    options: &SshOptions,
) -> Result<RouteSpec, RouteError> {
    let pending = pending_after(saved, target, options);
    let hops = chain(&pending, target)?;
    check_chain(&pending, target, &hops)?;
    let jumps = hops
        .iter()
        .map(|hop| Ok(Hop::new(parse(hop)?, route_pin_name(&pending, hop)?)))
        .collect::<Result<Vec<_>, RouteError>>()?;
    RouteSpec::new(parse(target)?, route_pin_name(&pending, target)?, jumps)
        .map_err(RouteError::Spec)
}

/// One `(target, spec)` per saved host, direct hosts included. Two saved
/// spellings of one `Target` are one SDK entry: the first one listed.
pub(crate) fn table(saved: &SavedHosts) -> Result<Vec<(String, RouteSpec)>, RouteError> {
    let mut seen: Vec<Target> = Vec::new();
    let mut entries = Vec::with_capacity(saved.targets.len());
    for target in &saved.targets {
        let parsed = parse(target)?;
        if seen.contains(&parsed) {
            continue;
        }
        seen.push(parsed);
        entries.push((
            target.clone(),
            spec(saved, target, &saved.options_of(target))?,
        ));
    }
    Ok(entries)
}

/// Publishes `saved`'s table; an empty one if it has none or the SDK refuses.
pub(crate) fn publish(saved: &SavedHosts) -> Result<()> {
    let entries = match table(saved) {
        Ok(entries) => entries,
        Err(error) => {
            publish_empty();
            return Err(Error::Route(error));
        }
    };
    set_routes(entries).map_err(|error| {
        crate::diagnostics::record("route_table_refused");
        Error::Ssh(error.to_string())
    })
}

/// Publishes an empty table: every saved-host dial then refuses.
pub(crate) fn publish_empty() {
    crate::diagnostics::record("route_table_refused");
    // The SDK keeps the empty table it was given; there is nothing to refuse.
    let _ = set_routes(Vec::new());
}

fn set_routes(
    entries: Vec<(String, RouteSpec)>,
) -> std::result::Result<(), sheprd_client::ssh::RouteTableError> {
    #[cfg(all(test, not(target_os = "ios")))]
    published::record(&entries);
    sheprd_client::ssh::set_routes(entries)
}

/// Whether some target saved before and after has another route: its pin
/// name, or the targets or pin names of its chain.
pub(crate) fn affects_dials(before: &SavedHosts, after: &SavedHosts) -> bool {
    !changed(before, after).is_empty()
}

/// The targets saved before and after whose `spec` differs.
pub(crate) fn changed(before: &SavedHosts, after: &SavedHosts) -> BTreeSet<String> {
    before
        .targets
        .iter()
        .filter(|&target| after.targets.contains(target))
        .filter(|target| {
            spec(before, target, &before.options_of(target)).ok()
                != spec(after, target, &after.options_of(target)).ok()
        })
        .cloned()
        .collect()
}

/// The tables published on this thread, for host tests: `set_routes` keeps
/// nothing off iOS.
#[cfg(all(test, not(target_os = "ios")))]
pub(crate) mod published {
    use sheprd_client::ssh::RouteSpec;
    use std::cell::RefCell;

    thread_local! {
        static TABLES: RefCell<Vec<Vec<(String, RouteSpec)>>> = const { RefCell::new(Vec::new()) };
    }

    pub(super) fn record(entries: &[(String, RouteSpec)]) {
        TABLES.with(|tables| tables.borrow_mut().push(entries.to_vec()));
    }

    /// Every table published on this thread since the last call, oldest first.
    pub(crate) fn take() -> Vec<Vec<(String, RouteSpec)>> {
        TABLES.with(|tables| std::mem::take(&mut *tables.borrow_mut()))
    }
}
