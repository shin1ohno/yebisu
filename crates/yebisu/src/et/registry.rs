//! The ET sessions the app's Herdr 2 links run on (E2a, E3), by the link's
//! generation, which is unique in the process (`liveness.rs`). A link
//! carried by ET outlives a Background (`et/park.rs`) and is asked with
//! [`Carried::check`] on the return; one that fails is abandoned, and its
//! host's next dial is SSH ([`take_lost`]).
//!
//! Entries hold the session's control weakly: the core's stream owns the
//! session, so an entry dies with the connection it described.
use super::{
    pinning,
    seam::{Link, Watch},
};
use crate::hosts::mutants::{Mutant, mutated};
use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc, Mutex, PoisonError, Weak,
        atomic::{AtomicBool, Ordering},
    },
    time::SystemTime,
};

/// The credential and trust revisions of the host settings' owner
/// (`host_settings/authority.rs`), as a session was made under them.
pub(crate) type Revisions = (u64, u64);

/// Reads the owner's current revisions; `None` when it cannot tell.
pub(crate) type CurrentRevisions = Box<dyn Fn() -> Option<Revisions> + Send + Sync>;

/// The app's side of one ET session: whether it may go on (`Watch`).
pub(crate) struct Guard {
    host: String,
    revisions: Revisions,
    current: CurrentRevisions,
    revoked: AtomicBool,
}

impl Guard {
    pub(crate) fn new(host: &str, revisions: Revisions, current: CurrentRevisions) -> Self {
        Self {
            host: host.to_owned(),
            revisions,
            current,
            revoked: AtomicBool::new(false),
        }
    }

    /// Nothing revoked the session: no change of its ET setting, no removal
    /// of its host, and the device key and the pins are as they were when it
    /// was made (E2a, revocation).
    pub(crate) fn valid(&self) -> bool {
        !self.revoked.load(Ordering::Acquire)
            && ((self.current)() == Some(self.revisions) || mutated(Mutant::EtIgnoresRevisions))
    }

    pub(crate) fn revoke(&self) {
        self.revoked.store(true, Ordering::Release);
    }

    pub(crate) fn host(&self) -> &str {
        &self.host
    }
}

impl Watch for Guard {
    fn cut(&self) -> bool {
        !pinning::record_cut(&self.host, SystemTime::now())
    }

    fn may_reconnect(&self) -> bool {
        self.valid() && !pinning::pinned(&self.host)
    }
}

struct Entry {
    link: Weak<dyn Link>,
    guard: Arc<Guard>,
}

/// A live ET session of a link.
pub(crate) struct Carried {
    pub(crate) link: Arc<dyn Link>,
    pub(crate) guard: Arc<Guard>,
}

impl Carried {
    /// Whether the session may go on and answers: revoked ones are killed
    /// first. Blocks for up to the client's 3 s: a worker only.
    pub(crate) fn check(&self) -> bool {
        if !self.guard.valid() {
            crate::diagnostics::record("et_revoked");
            self.link.kill();
            return false;
        }
        self.link.check_now()
    }
}

static ENTRIES: Mutex<BTreeMap<u64, Entry>> = Mutex::new(BTreeMap::new());
/// Hosts whose ET link was lost: their next dial is SSH.
static LOST: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

thread_local! {
    /// The generation of the link whose dial runs on this thread.
    static DIALING: Cell<Option<u64>> = const { Cell::new(None) };
}

/// Runs `dial` as the dial of the link `generation`: an ET session it starts
/// is registered under that generation.
pub(crate) fn dialing<T>(generation: u64, dial: impl FnOnce() -> T) -> T {
    struct Restore(Option<u64>);
    impl Drop for Restore {
        fn drop(&mut self) {
            DIALING.with(|dialing| dialing.set(self.0));
        }
    }
    let _restore = Restore(DIALING.with(|dialing| dialing.replace(Some(generation))));
    dial()
}

/// Registers a session the dial on this thread started; the generation it
/// was registered under. A dial outside a link's (none runs today)
/// registers nothing: its session is never parked.
pub(crate) fn register(link: &Arc<dyn Link>, guard: Arc<Guard>) -> Option<u64> {
    let generation = DIALING.with(Cell::get)?;
    insert(generation, link, guard);
    Some(generation)
}

/// Drops the entry of the link `generation`: its core let the stream go.
pub(crate) fn forget(generation: u64) {
    ENTRIES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(&generation);
}

/// Registers `link` as the ET session of the link `generation`.
pub(crate) fn insert(generation: u64, link: &Arc<dyn Link>, guard: Arc<Guard>) {
    let mut entries = ENTRIES.lock().unwrap_or_else(PoisonError::into_inner);
    entries.retain(|_, entry| entry.link.strong_count() > 0);
    entries.insert(
        generation,
        Entry {
            link: Arc::downgrade(link),
            guard,
        },
    );
}

/// The live ET session of the link `generation`, if it runs on one.
pub(crate) fn carried(generation: u64) -> Option<Carried> {
    let mut entries = ENTRIES.lock().unwrap_or_else(PoisonError::into_inner);
    let entry = entries.get(&generation)?;
    let Some(link) = entry.link.upgrade() else {
        entries.remove(&generation);
        return None;
    };
    Some(Carried {
        link,
        guard: entry.guard.clone(),
    })
}

/// Gives up the ET session of the link `generation`, which did not answer
/// or ended: it is killed without waiting, and its host's next dial is SSH.
/// Whether the link ran on ET.
pub(crate) fn abandon(generation: u64) -> bool {
    let entry = ENTRIES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(&generation);
    let Some(entry) = entry else {
        return false;
    };
    if let Some(link) = entry.link.upgrade() {
        link.kill();
    }
    mark_lost(entry.guard.host());
    true
}

/// Marks `host`'s ET link lost: its next dial is SSH.
pub(crate) fn mark_lost(host: &str) {
    let fresh = LOST
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(host.to_owned());
    if fresh {
        crate::diagnostics::record("et_lost");
    }
}

/// Revokes and kills every ET session of `host`: its ET setting changed or
/// it was removed (E2a, revocation).
pub(crate) fn revoke_host(host: &str) {
    let revoked = {
        let mut entries = ENTRIES.lock().unwrap_or_else(PoisonError::into_inner);
        let generations = entries
            .iter()
            .filter(|(_, entry)| entry.guard.host() == host)
            .map(|(generation, _)| *generation)
            .collect::<Vec<_>>();
        generations
            .into_iter()
            .filter_map(|generation| entries.remove(&generation))
            .collect::<Vec<_>>()
    };
    for entry in revoked {
        entry.guard.revoke();
        if let Some(link) = entry.link.upgrade() {
            crate::diagnostics::record("et_revoked");
            link.kill();
        }
    }
}

/// Whether `host`'s ET link was lost since its last dial; the dial that
/// asks dials SSH, the one after it may try ET again.
pub(crate) fn take_lost(host: &str) -> bool {
    LOST.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(host)
}
