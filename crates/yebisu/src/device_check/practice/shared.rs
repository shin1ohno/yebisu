//! What a host's thread and the session know of each other without waiting for
//! a letter: short locks that neither holds while it does anything.
use std::{
    collections::BTreeSet,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

/// The state of a host that an act made, as its viewers hear of it: on Herdr 1
/// the boot and the board's revision, on Herdr 2 the document's version.
pub(crate) type Mark = (String, u64);

#[derive(Clone, Default)]
pub(super) struct Shared(Arc<Inner>);

#[derive(Default)]
struct Inner {
    /// The prefix in the host's Herdr config file. The app reads the file, the
    /// daemon its keys.
    prefix: Mutex<Option<String>>,
    /// The terminals or the document of a Herdr 2 core are not those of its
    /// start any more, so the next gesture needs a new core.
    changed: AtomicBool,
    /// The `open` asked for last starts a new core.
    replaced: AtomicBool,
    /// Nobody answers a dial, since the `open` asked for last; and a connection of
    /// the host from before that hangs.
    away: AtomicBool,
    silent: AtomicBool,
    was_silent: AtomicBool,
    /// What `open` or `arrange` made; `None` until the host has done it.
    start: Mutex<Option<Mark>>,
    /// The panes whose program asked for every key as a key.
    reports: Mutex<BTreeSet<String>>,
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    /// As an act names it (`ctrl-a`).
    pub(super) fn set_prefix(&self, prefix: Option<&str>) {
        *lock(&self.0.prefix) = prefix.map(|prefix| prefix.replace('-', "+"));
    }
    /// The text of the config file. `None` is a host without one, which has
    /// Herdr's defaults.
    pub(super) fn profile(&self) -> Option<String> {
        let prefix = lock(&self.0.prefix).clone()?;
        Some(format!("[keys]\nprefix = \"{prefix}\"\n"))
    }

    pub(super) fn set_changed(&self, changed: bool) {
        self.0.changed.store(changed, Ordering::Release);
    }
    pub(super) fn changed(&self) -> bool {
        self.0.changed.load(Ordering::Acquire)
    }
    /// The session asked for `open`. The host's thread clears `changed` when it
    /// does it, so this is noted before.
    pub(super) fn opening(&self, away: bool) {
        self.0.replaced.store(self.changed(), Ordering::Release);
        self.0.away.store(away, Ordering::Release);
        let silent = self.0.silent.swap(false, Ordering::AcqRel);
        self.0.was_silent.store(silent, Ordering::Release);
    }
    pub(super) fn away(&self) -> bool {
        self.0.away.load(Ordering::Acquire)
    }
    pub(super) fn was_silent(&self) -> bool {
        self.0.was_silent.load(Ordering::Acquire)
    }
    /// The host hangs from now on.
    pub(super) fn silence(&self) {
        self.0.silent.store(true, Ordering::Release);
    }
    pub(super) fn replaced(&self) -> bool {
        self.0.replaced.load(Ordering::Acquire)
    }

    pub(super) fn set_reports(&self, panes: BTreeSet<String>) {
        *lock(&self.0.reports) = panes;
    }
    pub(super) fn reports(&self, pane: &str) -> bool {
        lock(&self.0.reports).contains(pane)
    }

    /// The session asked for another state.
    pub(super) fn await_start(&self) {
        *lock(&self.0.start) = None;
    }
    pub(super) fn started(&self, mark: Mark) {
        *lock(&self.0.start) = Some(mark);
    }
    pub(super) fn start(&self) -> Option<Mark> {
        lock(&self.0.start).clone()
    }
}
