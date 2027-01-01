//! The ET sessions the app's Herdr 2 links run on (E2a, E3), by the link's
//! generation, which is unique in the process (`liveness.rs`). A link
//! carried by ET outlives a Background (`et/park.rs`) and is asked with
//! [`Carried::check`] on the return; one that fails is abandoned, and its
//! host's next dial is SSH ([`take_lost`]).
//!
//! Entries hold the session's control weakly: the core's stream owns the
//! session, so an entry dies with the connection it described.
//!
//! A revocation reaches the sessions registered before it ([`revoke_host`])
//! and, through each host's [`Epoch`], the one a dial is starting: the dial
//! takes the epoch before it reads the host's ET setting, and [`register`]
//! refuses its session when a revocation came since (review N2).
use super::{
    pinning,
    seam::{Link, Watch},
};
use crate::hosts::mutants::{Mutant, mutated};
use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError, Weak,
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

/// How many times a host's ET sessions were revoked ([`revoke_host`]): its
/// ET setting changed, or it was removed. A dial takes the epoch before it
/// reads the host's setting, and [`register`] compares it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Epoch(u64);

/// Something revoked a session while its dial ran: it was not registered.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Revoked;

/// The live sessions by their link's generation, and each host's epoch,
/// under one lock: a revocation counts and sweeps in one step, and a
/// registration compares and inserts in one. A session is therefore either
/// registered before a revocation, which kills it, or compared after it and
/// refused.
struct Sessions {
    entries: BTreeMap<u64, Entry>,
    revocations: BTreeMap<String, u64>,
}

impl Sessions {
    fn epoch(&self, host: &str) -> Epoch {
        Epoch(self.revocations.get(host).copied().unwrap_or_default())
    }

    fn insert(&mut self, generation: u64, link: &Arc<dyn Link>, guard: Arc<Guard>) {
        self.entries
            .retain(|_, entry| entry.link.strong_count() > 0);
        self.entries.insert(
            generation,
            Entry {
                link: Arc::downgrade(link),
                guard,
            },
        );
    }
}

static SESSIONS: Mutex<Sessions> = Mutex::new(Sessions {
    entries: BTreeMap::new(),
    revocations: BTreeMap::new(),
});
/// Hosts whose ET link was lost: their next dial is SSH.
static LOST: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

fn sessions() -> MutexGuard<'static, Sessions> {
    SESSIONS.lock().unwrap_or_else(PoisonError::into_inner)
}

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

/// The generation of the dial on this thread.
#[cfg(test)]
pub(crate) fn dialed() -> Option<u64> {
    DIALING.with(Cell::get)
}

/// `host`'s epoch now. A dial takes it before it reads the host's ET
/// setting and hands it to [`register`].
pub(crate) fn epoch(host: &str) -> Epoch {
    sessions().epoch(host)
}

/// Registers a session the dial on this thread started; the generation it
/// was registered under. A dial outside [`dialing`] registers
/// nothing: its session is never parked, and nothing can revoke it, so every
/// dial runs inside. The answer deck's own one does too, under a generation
/// no view has.
///
/// A session that something revoked while its dial ran is refused instead,
/// and its guard revoked, so it never reconnects (review N2): its host's
/// epoch is no longer `epoch` (its ET setting changed or it was removed
/// after the dial read the setting), or its credential or trust revisions
/// changed ([`Guard::valid`]). Its dial ends it and takes SSH
/// (`transport.rs`).
pub(crate) fn register(
    link: &Arc<dyn Link>,
    guard: Arc<Guard>,
    epoch: Epoch,
) -> Result<Option<u64>, Revoked> {
    let generation = DIALING.with(Cell::get);
    let unchecked = mutated(Mutant::EtRegistersRevoked);
    // Asks the host settings' owner, so outside the lock.
    if unchecked || guard.valid() {
        let mut sessions = sessions();
        if unchecked || sessions.epoch(guard.host()) == epoch {
            if let Some(generation) = generation {
                sessions.insert(generation, link, guard);
            }
            return Ok(generation);
        }
    }
    guard.revoke();
    Err(Revoked)
}

/// Drops the entry of the link `generation`: its core let the stream go.
pub(crate) fn forget(generation: u64) {
    sessions().entries.remove(&generation);
}

/// Host tests: registers `link` as the ET session of the link `generation`,
/// as a dial's registration that nothing revoked does.
#[cfg(all(test, not(target_os = "ios")))]
pub(crate) fn insert(generation: u64, link: &Arc<dyn Link>, guard: Arc<Guard>) {
    sessions().insert(generation, link, guard);
}

/// The live ET session of the link `generation`, if it runs on one.
pub(crate) fn carried(generation: u64) -> Option<Carried> {
    let mut sessions = sessions();
    let entry = sessions.entries.get(&generation)?;
    let Some(link) = entry.link.upgrade() else {
        sessions.entries.remove(&generation);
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
    let entry = sessions().entries.remove(&generation);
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
/// it was removed (E2a, revocation). Its epoch moves on, so a session a dial
/// is starting is refused at its registration (review N2).
pub(crate) fn revoke_host(host: &str) {
    let revoked = {
        let mut sessions = sessions();
        *sessions.revocations.entry(host.to_owned()).or_default() += 1;
        let entries = &mut sessions.entries;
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
