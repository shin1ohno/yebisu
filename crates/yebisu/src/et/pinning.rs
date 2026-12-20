//! Mitigation 4 of docs/et-transport.md: a host whose live ET link the
//! server side cut [`CUTS`] times within [`WINDOW`] dials SSH until the app
//! exits, and diagnostics say `et_pinned_ssh`. Whoever knows a client id can
//! take its connection over again and again (threat T9); this bounds how
//! long that keeps a host from working.
//!
//! Times are the system clock's, which runs on while the device sleeps
//! (the grace's reason, `background_grace.rs`). A cut dated later than
//! `now` (the clock went back) keeps counting until it ages out.
use crate::hosts::mutants::{Mutant, mutated};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Mutex, PoisonError},
    time::{Duration, SystemTime},
};

/// Cuts within [`WINDOW`] that pin a host to SSH.
pub(crate) const CUTS: usize = 3;
/// How long a cut counts.
pub(crate) const WINDOW: Duration = Duration::from_secs(10 * 60);

/// The cuts of each host, and the hosts pinned to SSH.
pub(crate) struct Ledger {
    cuts: BTreeMap<String, Vec<SystemTime>>,
    pinned: BTreeSet<String>,
}

impl Ledger {
    pub(crate) const fn new() -> Self {
        Self {
            cuts: BTreeMap::new(),
            pinned: BTreeSet::new(),
        }
    }

    /// Records a cut of `host`'s live link at `now`. Whether `host` dials
    /// SSH from now on: this cut was the [`CUTS`]th within [`WINDOW`], or an
    /// earlier one was.
    pub(crate) fn cut(&mut self, host: &str, now: SystemTime) -> bool {
        if self.pinned.contains(host) {
            return true;
        }
        let cuts = self.cuts.entry(host.to_owned()).or_default();
        cuts.retain(|at| match now.duration_since(*at) {
            Ok(age) => age < WINDOW,
            Err(_) => true,
        });
        cuts.push(now);
        if cuts.len() < CUTS || mutated(Mutant::EtIgnoresCuts) {
            return false;
        }
        self.cuts.remove(host);
        self.pinned.insert(host.to_owned());
        true
    }

    /// Whether `host` dials SSH until the app exits.
    pub(crate) fn pinned(&self, host: &str) -> bool {
        self.pinned.contains(host)
    }
}

impl Default for Ledger {
    fn default() -> Self {
        Self::new()
    }
}

/// The process's ledger: a pin lasts until the app exits.
static LEDGER: Mutex<Ledger> = Mutex::new(Ledger::new());

/// [`Ledger::cut`] on the process's ledger; records `et_pinned_ssh` when
/// this cut pins the host.
pub(crate) fn record_cut(host: &str, now: SystemTime) -> bool {
    let mut ledger = LEDGER.lock().unwrap_or_else(PoisonError::into_inner);
    let before = ledger.pinned(host);
    let pinned = ledger.cut(host, now);
    if pinned && !before {
        crate::diagnostics::record("et_pinned_ssh");
    }
    pinned
}

/// [`Ledger::pinned`] on the process's ledger.
pub(crate) fn pinned(host: &str) -> bool {
    LEDGER
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .pinned(host)
}
