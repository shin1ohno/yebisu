//! `Store::commit`, the one write path of the hosts file (C1.3). It holds the
//! settings-file guard from the first read to the last write, so a save, a
//! trust and a delete never interleave, and keeps invariant P: every name in
//! `ssh/known_hosts` that holds pins is the pin name of a saved host.
//!
//! Two orderings keep P at every instant, crashes included: a pin's owner is
//! written before the pin (Trust: `write`, then `trust_host_key`), and a
//! name's pins are forgotten before its last owner goes (forget, then
//! `write`). A crash between steps can leave a saved host without pins, which
//! fails closed as untrusted; it never leaves a pin without an owner.
//!
//! No other yebisu code pins or forgets a host key.
use super::{
    MAX_SAVED_HOSTS, SavedHosts, Store, invalid,
    mutants::{Mutant, mutated},
    next_selection, parse, pin_owners,
    routes::{self, RouteError},
    settings_file_guard,
    ssh_options::SshOptions,
    valid_name,
};
use crate::{Error, Result};
use herdr_ssh::{KnownHosts, PinName, Pins};
use std::{collections::BTreeSet, path::Path};

/// The target's saved state when a job started (F-4): a commit made for a
/// stale job is refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Baseline {
    Absent,
    Saved(SshOptions),
}

impl Baseline {
    /// `Absent` when `target` is not saved, else its stored options.
    pub(crate) fn of(saved: &SavedHosts, target: &str) -> Self {
        if saved.targets.iter().any(|saved| saved == target) {
            Self::Saved(saved.options_of(target))
        } else {
            Self::Absent
        }
    }
}

/// A host key the user approved after a scan, as the Trust path pins it.
pub(crate) trait OfferedKey {
    /// The name the scan read the pins under and the keys are pinned under.
    fn pin_name(&self) -> &PinName;
    /// `SHA256:…` of each offered key.
    fn fingerprints(&self) -> Vec<String>;
    /// Pins exactly the offered keys; refused if the name gained pins since.
    fn trust_host_key(&self) -> Result<()>;
}

#[cfg(target_os = "ios")]
impl OfferedKey for sheprd_client::ssh::NewHostKey {
    fn pin_name(&self) -> &PinName {
        sheprd_client::ssh::NewHostKey::pin_name(self)
    }

    fn fingerprints(&self) -> Vec<String> {
        self.fingerprints
            .iter()
            .map(|offered| offered.fingerprint.clone())
            .collect()
    }

    fn trust_host_key(&self) -> Result<()> {
        sheprd_client::ssh::trust_host_key(self).map_err(|error| Error::Ssh(error.to_string()))
    }
}

/// What a commit changes for its target.
pub(super) enum Change<'a> {
    /// Add or update; `None` keeps the stored name or options.
    Save {
        name: Option<&'a str>,
        options: Option<&'a SshOptions>,
    },
    /// Forget the host and every record of it.
    Delete { layouts: Option<&'a Path> },
}

/// What a commit left saved, and whether it wrote the file.
pub(super) struct Committed {
    pub(super) hosts: SavedHosts,
    pub(super) written: bool,
}

impl Store {
    /// Saves `target` with `name` and `options`. `None` keeps what is stored;
    /// an empty name or `SshOptions::default()` clears it. With a baseline,
    /// a target whose saved state changed since is refused.
    pub(crate) fn save_host(
        &self,
        target: &str,
        name: Option<&str>,
        options: Option<&SshOptions>,
        baseline: Option<&Baseline>,
    ) -> Result<SavedHosts> {
        let change = Change::Save { name, options };
        Ok(self.commit(target, change, baseline, None)?.hosts)
    }

    /// Saves `target` with `options`, then pins `key` under its pin name: the
    /// owner is written first.
    pub(crate) fn save_and_trust(
        &self,
        target: &str,
        name: Option<&str>,
        options: &SshOptions,
        key: &impl OfferedKey,
        baseline: &Baseline,
    ) -> Result<SavedHosts> {
        let change = Change::Save {
            name,
            options: Some(options),
        };
        Ok(self
            .commit(target, change, Some(baseline), Some(key as &dyn OfferedKey))?
            .hosts)
    }

    /// Omitted names keep the existing value; an explicit empty name clears it.
    #[cfg_attr(
        not(all(test, not(target_os = "ios"))),
        allow(
            dead_code,
            reason = "the Simulator QA seed (app.rs, test-support) and host tests call it"
        )
    )]
    pub(crate) fn save_with_name(&self, target: &str, name: Option<&str>) -> Result<()> {
        self.save_host(target, name, None, None).map(drop)
    }

    /// Adds the hosts `merge` puts after the saved ones. It changes none that
    /// is saved and pins nothing: the added hosts have no trusted key, unless
    /// their address already had one.
    pub(super) fn add_hosts<T>(
        &self,
        merge: impl FnOnce(&SavedHosts, &dyn Fn(&PinName) -> Result<bool>) -> Result<(SavedHosts, T)>,
    ) -> Result<(SavedHosts, T)> {
        let guard = settings_file_guard::lock()?;
        let before = self.load_hosts()?;
        let known_hosts = KnownHosts::new(self.root.join("ssh/known_hosts"));
        let (after, answer) = merge(&before, &|name| match known_hosts.pins(name) {
            Ok(Pins::None) => Ok(false),
            Ok(Pins::Keys(keys)) => Ok(!keys.is_empty()),
            Err(error) => Err(ssh_error(error)),
        })?;
        let added: BTreeSet<String> = after
            .targets
            .iter()
            .filter(|target| !before.targets.contains(target))
            .cloned()
            .collect();
        if added.is_empty() {
            return Ok((before, answer));
        }
        routes::validate(&after).map_err(refused)?;
        routes::validate_keys(&after, &added, &|name: &PinName| known_hosts.pins(name))
            .map_err(refused)?;
        // As for one new host: no approval of an old one carries over.
        guard.retire()?;
        for target in &added {
            self.forget_settings_file_locked(target, &guard)?;
        }
        self.write(&after)?;
        step("write");
        routes::publish(&after)?;
        step("publish");
        Ok((after, answer))
    }

    pub(super) fn commit(
        &self,
        target: &str,
        change: Change<'_>,
        baseline: Option<&Baseline>,
        key: Option<&dyn OfferedKey>,
    ) -> Result<Committed> {
        parse(target)?;
        let guard = settings_file_guard::lock()?;
        let before = self.load_hosts()?;
        if let Some(baseline) = baseline
            && !mutated(Mutant::NoBaseline)
            && Baseline::of(&before, target) != *baseline
        {
            return Err(Error::ChangedMeanwhile);
        }
        let saved = before.targets.iter().any(|saved| saved == target);
        let delete = matches!(change, Change::Delete { .. });
        if delete {
            if !saved {
                return Ok(Committed {
                    hosts: before,
                    written: false,
                });
            }
            let dependants = dependants(&before, target);
            if !dependants.is_empty() {
                return Err(Error::JumpInUse {
                    target: target.to_owned(),
                    dependants: dependants.join(", "),
                });
            }
        }
        if !saved || delete {
            // No settings-file approval outlives the host, nor carries over
            // to a new host saved under an old string.
            guard.retire()?;
            self.forget_settings_file_locked(target, &guard)?;
        }
        let after = changed_hosts(&before, target, &change)?;
        routes::validate(&after).map_err(refused)?;
        let known_hosts = KnownHosts::new(self.root.join("ssh/known_hosts"));
        if !delete {
            let mut checked = routes::changed(&before, &after);
            checked.insert(target.to_owned());
            routes::validate_keys(&after, &checked, &|name: &PinName| known_hosts.pins(name))
                .map_err(refused)?;
        }
        if let Some(key) = key {
            if *key.pin_name() != routes::pin_name(&after, target)? {
                return Err(Error::PinNameMismatch);
            }
            offered_key_shared(&after, target, key, &known_hosts)?;
        }
        let orphans = pin_owners::orphaned(&before, &after, target);
        // A dial reads only owned names, so pins forgotten under a name no
        // saved host owned before (stranded pins) change no dial: only a
        // name that loses its last owner, a trust or a changed route bumps.
        let relevant = orphans
            .iter()
            .any(|name| !pin_owners::owners(&before, name).is_empty())
            || key.is_some()
            || routes::affects_dials(&before, &after);
        // Before the pins change, so no P15 read keeps the old ones, and
        // after, since a failed step may still have changed them and a dial
        // in between may have read them (C1.3 "Bump order").
        let owner = crate::host_settings::authority::owner();
        if relevant {
            owner.bump_trust();
            step("bump");
        }
        let result = (|| -> Result<()> {
            if !mutated(Mutant::NoForget) {
                for name in &orphans {
                    let pins = known_hosts.pins(name).map_err(ssh_error)?;
                    if matches!(&pins, Pins::Keys(keys) if !keys.is_empty()) {
                        known_hosts
                            .forget_if_matches(name, &pins)
                            .map_err(ssh_error)?;
                        crate::diagnostics::record("pins_forgotten_unowned");
                        step("forget");
                    }
                }
            }
            if let Change::Delete { layouts } = &change {
                crate::core::forget_host_layouts(*layouts, target)?;
            }
            self.write(&after)?;
            step("write");
            routes::publish(&after)?;
            step("publish");
            if let Some(key) = key {
                key.trust_host_key()?;
                step("trust");
            }
            Ok(())
        })();
        if relevant {
            owner.bump_trust();
            step("bump");
        }
        result?;
        Ok(Committed {
            hosts: after,
            written: true,
        })
    }
}

/// `before` with `change` applied to `target`.
fn changed_hosts(before: &SavedHosts, target: &str, change: &Change<'_>) -> Result<SavedHosts> {
    let mut after = before.clone();
    match change {
        Change::Save { name, options } => {
            if !after.targets.iter().any(|saved| saved == target) {
                if after.targets.len() >= MAX_SAVED_HOSTS {
                    return Err(invalid("at most 32 saved hosts"));
                }
                after.targets.push(target.to_owned());
            }
            if let Some(name) = name {
                let name = name.trim();
                if name.is_empty() {
                    after.names.remove(target);
                } else {
                    if !valid_name(name) {
                        return Err(invalid("invalid display name"));
                    }
                    after.names.insert(target.to_owned(), name.to_owned());
                }
            }
            if let Some(options) = options {
                if options.is_empty() {
                    after.ssh_options.remove(target);
                } else {
                    after
                        .ssh_options
                        .insert(target.to_owned(), (*options).clone());
                }
            }
            after.selected = target.to_owned();
        }
        Change::Delete { .. } => {
            if let Some(index) = after.targets.iter().position(|saved| saved == target) {
                after.targets.remove(index);
                after.names.remove(target);
                after.ssh_options.remove(target);
                if after.selected == target {
                    after.selected = next_selection(&after.targets, index);
                }
            }
        }
    }
    Ok(after)
}

/// The saved hosts whose stored jumps name `target`, in list order.
fn dependants(saved: &SavedHosts, target: &str) -> Vec<String> {
    saved
        .targets
        .iter()
        .filter(|host| {
            saved
                .ssh_options
                .get(*host)
                .is_some_and(|options| options.jumps.iter().any(|jump| jump == target))
        })
        .cloned()
        .collect()
}

/// Refuses an offered key that is pinned for a jump of `target`'s pending
/// route (F-5): that jump answered with its own key.
fn offered_key_shared(
    after: &SavedHosts,
    target: &str,
    key: &dyn OfferedKey,
    known_hosts: &KnownHosts,
) -> Result<()> {
    if mutated(Mutant::NoKeyCheck) {
        return Ok(());
    }
    let offered = key.fingerprints();
    for jump in routes::chain(after, target).map_err(refused)? {
        let Pins::Keys(keys) = known_hosts
            .pins(&routes::pin_name(after, &jump)?)
            .map_err(ssh_error)?
        else {
            continue;
        };
        if keys
            .iter()
            .any(|pinned| offered.contains(&pinned.fingerprint()))
        {
            return Err(refused(RouteError::KeyShared {
                target: target.to_owned(),
                jump,
            }));
        }
    }
    Ok(())
}

/// A refused route, with its diagnostic code.
fn refused(error: RouteError) -> Error {
    crate::diagnostics::record(match error {
        RouteError::KeyShared { .. } => "route_key_shared",
        _ => "route_options_invalid",
    });
    Error::Route(error)
}

fn ssh_error(error: herdr_ssh::Error) -> Error {
    Error::Ssh(error.to_string())
}

/// The recording seam of YT-5h: each step of a commit, in order, on this
/// thread. Nothing is kept outside host tests.
#[cfg(all(test, not(target_os = "ios")))]
pub(crate) mod steps {
    use std::cell::RefCell;

    thread_local! {
        static STEPS: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
    }

    pub(super) fn record(step: &'static str) {
        STEPS.with(|steps| steps.borrow_mut().push(step));
    }

    /// The steps since the last call, oldest first.
    pub(crate) fn take() -> Vec<&'static str> {
        STEPS.with(|steps| std::mem::take(&mut *steps.borrow_mut()))
    }
}

#[cfg(all(test, not(target_os = "ios")))]
fn step(name: &'static str) {
    steps::record(name);
}

#[cfg(not(all(test, not(target_os = "ios"))))]
fn step(_name: &'static str) {}
