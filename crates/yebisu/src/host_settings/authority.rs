//! The retained read authority and the single owner that fences it.
//!
//! The connection owner (`core::connect`) reads the saved host's pins and the
//! installation key once, as part of dialing, and leaves a copy here. P15
//! never loads, creates, recovers or looks for a key: with no copy there is
//! nothing to read with (security-plan-2 sections 1 and 2).
use super::{ConfigPath, Error, HostId, Identity};
use herdr_ssh::{ClientKey, Pins, Route, Target};
use sheprd_client::ssh::Resolved;
use std::{
    collections::{BTreeMap, HashMap},
    fmt,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, ThreadId},
    time::Instant,
};

/// What `core::connect` kept from one dial, before its generation is known:
/// the route, target and pins it resolved, and the key it signed with.
pub(crate) struct Retained {
    pub(crate) host: String,
    pub(crate) resolved: Resolved,
    pub(crate) key: ClientKey,
    pub(crate) credential_revision: u64,
    pub(crate) trust_revision: u64,
}

/// An immutable copy of the key and resolved route one connection dialed
/// with.
#[derive(Clone)]
pub(crate) struct ReadAuthority {
    host: String,
    resolved: Resolved,
    key: ClientKey,
    generation: u64,
    credential_revision: u64,
    trust_revision: u64,
}

impl ReadAuthority {
    /// The jumps the dial went through, each with its pins.
    pub(crate) fn route(&self) -> &Route {
        &self.resolved.route
    }
    pub(crate) fn target(&self) -> &Target {
        &self.resolved.target
    }
    pub(crate) fn key(&self) -> &ClientKey {
        &self.key
    }
    pub(crate) fn pins(&self) -> &Pins {
        &self.resolved.pins
    }
}

/// Never prints the key, the pins or the target.
impl fmt::Debug for ReadAuthority {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReadAuthority")
            .field("generation", &self.generation)
            .field("credential_revision", &self.credential_revision)
            .field("trust_revision", &self.trust_revision)
            .finish_non_exhaustive()
    }
}

/// The only reader profile: `/usr/bin/python3 -I -S -B` and the fixed program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReaderProfile {
    Python3Isolated,
}

/// The saved host and file the settings page shows, as the owner entered them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Selection {
    pub(crate) host: String,
    pub(crate) path: Option<String>,
    /// The owner approved the reader profile for this host.
    pub(crate) reader_approved: bool,
}

/// Non-secret state for checking whether a completed page value is still current.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ViewStamp {
    pub(crate) selection: Option<Selection>,
    pub(crate) view_epoch: u64,
    pub(crate) credential_revision: u64,
    pub(crate) trust_revision: u64,
    pub(crate) bound_generation: Option<u64>,
}

/// Everything a read was accepted under; compared again before dispatch and
/// before publication.
#[derive(Clone, Debug)]
pub(crate) struct ApprovedReadContext {
    pub(crate) identity: Identity,
    pub(crate) authority: ReadAuthority,
    pub(crate) view_epoch: u64,
    pub(crate) accepted_at: Instant,
    pub(crate) profile: ReaderProfile,
}

#[derive(Default)]
struct Inner {
    /// Each dial's copy, by the worker thread that dialed: its own bind and
    /// retire are the only ones that take it (`core.rs`, one thread each).
    retained: HashMap<ThreadId, Retained>,
    /// The copy of each host's newest connection. Every host may hold one
    /// while several stay connected; reads use the selected host's only.
    bound: BTreeMap<String, ReadAuthority>,
    credential: u64,
    trust: u64,
    exhausted: bool,
    view_epoch: u64,
    selection: Option<Selection>,
    /// The cancel flag of the one read in flight, set by every change that
    /// makes its context stale (security-plan-2 section 1).
    armed: Option<Arc<AtomicBool>>,
}

impl Inner {
    /// Whatever is in flight stops now: a retired copy must not keep reading.
    fn trip(&mut self) {
        if let Some(cancel) = self.armed.take() {
            cancel.store(true, Ordering::Release);
        }
    }

    /// `host`'s copy changed: the read in flight, always the selected
    /// host's (`arm`), stops if it may have used it.
    fn trip_for(&mut self, host: &str) {
        if self
            .selection
            .as_ref()
            .is_none_or(|selection| selection.host == host)
        {
            self.trip();
        }
    }

    /// Drops `host`'s copy unless a newer connection than `generation` made
    /// it.
    fn drop_bound(&mut self, host: &str, generation: u64) {
        if self
            .bound
            .get(host)
            .is_some_and(|bound| bound.generation <= generation)
        {
            self.bound.remove(host);
            self.trip_for(host);
        }
    }

    fn holds(&self, context: &ApprovedReadContext) -> bool {
        let Some(selection) = self.selection.as_ref() else {
            return false;
        };
        !self.exhausted
            && self.view_epoch == context.view_epoch
            && context.identity.host.as_str() == selection.host
            && selection.path.as_deref() == Some(context.identity.path.as_str())
            && self.bound.get(&selection.host).is_some_and(|bound| {
                bound.host == selection.host
                    && bound.generation == context.authority.generation
                    && bound.generation == context.identity.connection_generation
                    && bound.credential_revision == self.credential
                    && bound.credential_revision == context.authority.credential_revision
                    && bound.trust_revision == self.trust
                    && bound.trust_revision == context.authority.trust_revision
            })
    }
}

/// The one process-wide owner of authority, revisions and the selected view.
#[derive(Default)]
pub(crate) struct Owner {
    inner: Mutex<Inner>,
}

impl Owner {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        // A panic while holding the lock leaves a state nobody vouches for.
        // Every caller below treats a poisoned owner as an exhausted one.
        self.inner.lock().unwrap_or_else(|poison| {
            let mut inner = PoisonError::into_inner(poison);
            inner.exhausted = true;
            inner.bound.clear();
            inner.retained.clear();
            inner.trip();
            inner
        })
    }

    /// The revisions a dial must snapshot BEFORE it reads pins and the key.
    pub(crate) fn revisions(&self) -> Result<(u64, u64), Error> {
        let inner = self.lock();
        if inner.exhausted {
            return Err(Error::UnsupportedIdentityFence);
        }
        Ok((inner.credential, inner.trust))
    }

    /// Called before and after every change of the pins, success or failure:
    /// a failed write may still have changed them.
    pub(crate) fn bump_trust(&self) {
        #[cfg(test)]
        TRUST_BUMPS.with(|bumps| bumps.set(bumps.get() + 1));
        let mut inner = self.lock();
        match inner.trust.checked_add(1) {
            Some(next) => inner.trust = next,
            None => inner.exhausted = true,
        }
        inner.bound.clear();
        inner.retained.clear();
        inner.trip();
    }

    /// Called before a key replacement starts, since an unknown outcome must
    /// still retire the old key, and again after it ends.
    pub(crate) fn bump_credential(&self) {
        let mut inner = self.lock();
        match inner.credential.checked_add(1) {
            Some(next) => inner.credential = next,
            None => inner.exhausted = true,
        }
        inner.bound.clear();
        inner.retained.clear();
        inner.trip();
    }

    /// Keeps the copy of the dial running on this thread until its bind.
    pub(crate) fn retain(&self, retained: Retained) {
        self.lock()
            .retained
            .insert(thread::current().id(), retained);
    }

    /// The dial on this thread now has its generation. Only this thread's
    /// copy is taken, so a dial never binds another's. A copy made under
    /// older revisions or for another host is dropped, not bound, and so is
    /// one older than `host`'s bound copy (a connection being replaced).
    pub(crate) fn bind(&self, host: &str, generation: u64) -> bool {
        let mut inner = self.lock();
        let Some(retained) = inner.retained.remove(&thread::current().id()) else {
            return false;
        };
        if inner.exhausted
            || retained.host != host
            || retained.credential_revision != inner.credential
            || retained.trust_revision != inner.trust
        {
            inner.drop_bound(host, generation);
            return false;
        }
        if inner
            .bound
            .get(host)
            .is_some_and(|bound| bound.generation > generation)
        {
            return false;
        }
        // The copy is replaced below, so a read that used it is stale.
        inner.trip_for(host);
        let bound = ReadAuthority {
            host: retained.host,
            resolved: retained.resolved,
            key: retained.key,
            generation,
            credential_revision: retained.credential_revision,
            trust_revision: retained.trust_revision,
        };
        inner.bound.insert(host.to_owned(), bound);
        true
    }

    /// `host`'s connection of `generation` ended on this thread: its key
    /// copy goes with it, and so does a copy this thread retained but never
    /// bound (a dial that failed after `retain`).
    pub(crate) fn retire(&self, host: &str, generation: u64) {
        let mut inner = self.lock();
        inner.retained.remove(&thread::current().id());
        if inner
            .bound
            .get(host)
            .is_some_and(|bound| bound.generation == generation)
        {
            inner.bound.remove(host);
            inner.trip_for(host);
        }
    }

    /// The page opened for `selection`; every earlier read becomes stale.
    pub(crate) fn select(&self, selection: Selection) -> Result<u64, Error> {
        let mut inner = self.lock();
        let Some(epoch) = inner.view_epoch.checked_add(1) else {
            inner.exhausted = true;
            inner.trip();
            return Err(Error::UnsupportedIdentityFence);
        };
        inner.view_epoch = epoch;
        inner.selection = Some(selection);
        inner.trip();
        Ok(epoch)
    }

    /// The page closed or the host changed.
    pub(crate) fn deselect(&self) {
        let mut inner = self.lock();
        match inner.view_epoch.checked_add(1) {
            Some(epoch) => inner.view_epoch = epoch,
            None => inner.exhausted = true,
        }
        inner.selection = None;
        inner.trip();
    }

    #[cfg(test)]
    pub(super) fn set_revisions_for_test(&self, credential: u64, trust: u64) {
        let mut inner = self.lock();
        inner.credential = credential;
        inner.trust = trust;
    }

    /// Read-only identity projection; never returns credentials or arms a read.
    pub(crate) fn view_stamp(&self) -> Option<ViewStamp> {
        let inner = self.lock();
        if inner.exhausted {
            return None;
        }
        let bound_generation = inner
            .selection
            .as_ref()
            .and_then(|selection| inner.bound.get(&selection.host))
            .and_then(|bound| {
                (bound.credential_revision == inner.credential
                    && bound.trust_revision == inner.trust
                    && inner
                        .selection
                        .as_ref()
                        .is_some_and(|selection| selection.host == bound.host))
                .then_some(bound.generation)
            });
        Some(ViewStamp {
            selection: inner.selection.clone(),
            view_epoch: inner.view_epoch,
            credential_revision: inner.credential,
            trust_revision: inner.trust,
            bound_generation,
        })
    }

    pub(crate) fn can_preview_read(&self, host: &str, generation: u64) -> bool {
        let inner = self.lock();
        !inner.exhausted
            && inner.bound.get(host).is_some_and(|bound| {
                bound.host == host
                    && bound.generation == generation
                    && bound.credential_revision == inner.credential
                    && bound.trust_revision == inner.trust
            })
    }

    /// One coherent snapshot of everything a read depends on, or the fixed
    /// reason there is nothing to read with.
    pub(crate) fn accept(
        &self,
        live_generation: u64,
        request: impl FnOnce(&str, ConfigPath) -> Result<Identity, Error>,
        now: Instant,
    ) -> Result<ApprovedReadContext, Error> {
        let inner = self.lock();
        if inner.exhausted {
            return Err(Error::UnsupportedIdentityFence);
        }
        let selection = inner.selection.as_ref().ok_or(Error::UnknownPath)?;
        // No key copy of this very connection comes first: it is the reason
        // for every Herdr 1 bridge, mock and replaced-key connection.
        let authority = inner
            .bound
            .get(&selection.host)
            .filter(|bound| bound.host == selection.host && bound.generation == live_generation)
            .filter(|bound| {
                bound.credential_revision == inner.credential && bound.trust_revision == inner.trust
            })
            .ok_or(Error::CredentialUnavailable)?;
        let path = ConfigPath::new(selection.path.as_deref().ok_or(Error::UnknownPath)?)?;
        if !selection.reader_approved {
            return Err(Error::UnsupportedReader);
        }
        HostId::new(&selection.host)?;
        let identity = request(&selection.host, path)?;
        Ok(ApprovedReadContext {
            identity,
            authority: authority.clone(),
            view_epoch: inner.view_epoch,
            accepted_at: now,
            profile: ReaderProfile::Python3Isolated,
        })
    }

    /// Whether `context` is still exactly what the owner holds.
    pub(crate) fn current(&self, context: &ApprovedReadContext) -> bool {
        self.lock().holds(context)
    }

    /// Checks `context` and, under the same lock, registers `cancel` as the
    /// flag every later invalidation sets. False: nothing may be sent.
    pub(crate) fn arm(&self, context: &ApprovedReadContext, cancel: &Arc<AtomicBool>) -> bool {
        let mut inner = self.lock();
        if !inner.holds(context) {
            return false;
        }
        inner.trip();
        inner.armed = Some(Arc::clone(cancel));
        true
    }

    /// The read that armed `cancel` is over.
    pub(crate) fn disarm(&self, cancel: &Arc<AtomicBool>) {
        let mut inner = self.lock();
        if inner
            .armed
            .as_ref()
            .is_some_and(|armed| Arc::ptr_eq(armed, cancel))
        {
            inner.armed = None;
        }
    }
}

#[cfg(test)]
#[path = "authority_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "authority_hosts_tests.rs"]
mod hosts_tests;

#[cfg(test)]
thread_local! {
    static TRUST_BUMPS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// How many trust bumps this thread made, on any owner.
#[cfg(all(test, not(target_os = "ios")))]
pub(crate) fn trust_bumps_on_this_thread() -> u64 {
    TRUST_BUMPS.with(std::cell::Cell::get)
}

/// Retires a connection's key copy when dropped, by a worker that returns
/// or panics alike.
pub(crate) struct RetireOnDrop {
    owner: &'static Owner,
    host: String,
    generation: u64,
}

impl RetireOnDrop {
    pub(crate) fn new(host: String, generation: u64) -> Self {
        Self::with_owner(owner(), host, generation)
    }

    pub(crate) fn with_owner(owner: &'static Owner, host: String, generation: u64) -> Self {
        Self {
            owner,
            host,
            generation,
        }
    }
}

impl Drop for RetireOnDrop {
    fn drop(&mut self) {
        self.owner.retire(&self.host, self.generation);
    }
}

/// The process-wide owner.
pub(crate) fn owner() -> &'static Owner {
    static OWNER: std::sync::OnceLock<Owner> = std::sync::OnceLock::new();
    OWNER.get_or_init(Owner::default)
}

/// The command before `remote_sh` wraps it.
#[cfg(all(test, not(target_os = "ios")))]
pub(crate) fn fixture_script(path: &str) -> Result<String, Error> {
    super::command::script(super::command::READER, &ConfigPath::new(path)?)
}

#[cfg(all(test, not(target_os = "ios")))]
pub(crate) fn fixture_command(path: &str) -> Result<String, Error> {
    super::command::command(&ConfigPath::new(path)?)
}
