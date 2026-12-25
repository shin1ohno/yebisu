//! The app-wide P15 read service: one worker, one pending slot, one result.
//!
//! No thread or task per request, no retry, and no second read while a
//! teardown is unproven (security-plan-2 section 5). A view opening and
//! closing never resets the quarantine: it lives in this process-wide value.
use super::{
    Error, FileState, HostId, Model, Request, Snapshot, State, TIMEOUT,
    authority::{ApprovedReadContext, Owner, ReaderProfile},
    collector::{Connector, SshConnector, collect},
    command, parse,
};
use std::{
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// What the settings page shows for the selected host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Status {
    /// Why no read could start, if that is so.
    pub(crate) unavailable: Option<Error>,
    pub(crate) state: State,
}

impl Slot {
    /// Drops the queued request of a quarantined service and says why.
    fn drop_pending(&mut self) {
        if self.pending.take().is_some() {
            self.model.disconnect();
            self.unavailable = Some(Error::UnsupportedTeardownFence);
        }
    }
}

impl Status {
    pub(crate) fn loading(&self) -> bool {
        matches!(self.state, State::Loading(_))
    }
}

struct Slot {
    model: Model,
    pending: Option<ApprovedReadContext>,
    running: Option<Arc<AtomicBool>>,
    quarantined: bool,
    unavailable: Option<Error>,
    started: bool,
    closed: bool,
    /// Whoever asked for the newest read shows its result. The worker thread
    /// outlives a window, so it does not keep one wake of its own.
    asked: crate::wake::Wake,
}

struct Shared {
    owner: &'static Owner,
    connector: Arc<dyn Connector>,
    slot: Mutex<Slot>,
    wake: Condvar,
    #[cfg(test)]
    gate: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

pub(crate) struct Service {
    shared: Arc<Shared>,
}

/// What one accepted read ended as.
enum Outcome {
    /// Nothing to publish: superseded before it dispatched.
    Discard,
    File(FileState),
}

impl Service {
    pub(super) fn new(owner: &'static Owner, connector: Arc<dyn Connector>) -> Self {
        Self {
            shared: Arc::new(Shared {
                owner,
                connector,
                slot: Mutex::new(Slot {
                    model: Model::default(),
                    pending: None,
                    running: None,
                    quarantined: false,
                    unavailable: None,
                    started: false,
                    closed: false,
                    asked: Default::default(),
                }),
                wake: Condvar::new(),
                #[cfg(test)]
                gate: Mutex::new(None),
            }),
        }
    }

    /// The service of this process.
    pub(crate) fn global() -> &'static Self {
        static SERVICE: std::sync::OnceLock<Service> = std::sync::OnceLock::new();
        SERVICE.get_or_init(|| Self::new(super::authority::owner(), Arc::new(SshConnector)))
    }

    /// Accepts one read of the owner's selected file, replacing any earlier one.
    pub(crate) fn begin(&self, live_generation: u64, now: Instant) {
        let shared = &self.shared;
        let mut slot = shared.lock();
        // The old read is invalid before anything about the new one is known.
        if let Some(cancel) = slot.running.take() {
            cancel.store(true, Ordering::Release);
        }
        slot.pending = None;
        slot.asked = crate::wake::current();
        if slot.quarantined {
            slot.model.disconnect();
            slot.unavailable = Some(Error::UnsupportedTeardownFence);
            return;
        }
        let model = &mut slot.model;
        let accepted = shared.owner.accept(
            live_generation,
            |host, path| match model.begin(HostId::new(host)?, live_generation, path, now)? {
                Request::Read { identity } => Ok(identity),
            },
            now,
        );
        match accepted {
            Ok(context) => {
                slot.unavailable = None;
                slot.pending = Some(context);
                if !slot.started {
                    slot.started = true;
                    let worker = Arc::clone(shared);
                    let spawned = std::thread::Builder::new()
                        .name("yebisu-p15-read".into())
                        .spawn(move || worker.work());
                    if spawned.is_err() {
                        slot.started = false;
                        slot.pending = None;
                        slot.model.disconnect();
                        slot.unavailable = Some(Error::Transport);
                        return;
                    }
                }
                shared.wake.notify_all();
            }
            Err(error) => {
                slot.model.disconnect();
                slot.unavailable = Some(error);
            }
        }
    }

    /// The page closed or the host changed: nothing of the read may publish.
    pub(crate) fn cancel(&self) {
        let mut slot = self.shared.lock();
        if let Some(cancel) = slot.running.take() {
            cancel.store(true, Ordering::Release);
        }
        slot.pending = None;
        slot.unavailable = None;
        slot.model.cancel();
    }

    pub(crate) fn status(&self, now: Instant) -> Status {
        let mut slot = self.shared.lock();
        if slot.model.expire(now)
            && let Some(cancel) = slot.running.take()
        {
            cancel.store(true, Ordering::Release);
        }
        Status {
            unavailable: slot.unavailable.clone(),
            state: slot.model.state().clone(),
        }
    }

    /// When the read in flight times out, which `status` then notices.
    pub(crate) fn deadline(&self) -> Option<Instant> {
        self.shared.lock().model.deadline()
    }

    #[cfg(test)]
    pub(super) fn before_publish(&self, hook: Arc<dyn Fn() + Send + Sync>) {
        *self
            .shared
            .gate
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(hook);
    }

    #[cfg(test)]
    pub(super) fn quarantined(&self) -> bool {
        self.shared.lock().quarantined
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        let mut slot = self.shared.lock();
        slot.closed = true;
        if let Some(cancel) = slot.running.take() {
            cancel.store(true, Ordering::Release);
        }
        self.shared.wake.notify_all();
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Slot> {
        // A panic under this lock must not let a read publish afterwards.
        self.slot.lock().unwrap_or_else(|poison| {
            let mut slot = PoisonError::into_inner(poison);
            slot.quarantined = true;
            slot.pending = None;
            slot
        })
    }

    fn work(&self) {
        loop {
            let (context, cancel) = {
                let mut slot = self.lock();
                loop {
                    if slot.closed {
                        return;
                    }
                    // The dispatch side of the fence: after an unproven
                    // teardown nothing queued is ever sent.
                    if slot.quarantined {
                        slot.drop_pending();
                    } else if let Some(context) = slot.pending.take() {
                        let cancel = Arc::new(AtomicBool::new(false));
                        slot.running = Some(Arc::clone(&cancel));
                        break (context, cancel);
                    }
                    slot = self.wake.wait(slot).unwrap_or_else(PoisonError::into_inner);
                }
            };
            let outcome = self.run(&context, &cancel);
            self.publish(&context, &cancel, outcome);
            self.owner.disarm(&cancel);
            let asked = self.lock().asked.clone();
            asked.raise();
        }
    }

    fn run(&self, context: &ApprovedReadContext, cancel: &Arc<AtomicBool>) -> Outcome {
        // The queue counts against the total deadline, and the owner is asked
        // again right before anything is sent. Arming hands the owner this
        // read's cancel flag: a credential, trust, host or view change from
        // now on stops it in flight, not only at publication.
        let budget =
            TIMEOUT.saturating_add(jump_allowance(context.authority.route().jumps().len()));
        let Some(deadline) = context.accepted_at.checked_add(budget) else {
            return Outcome::File(FileState::Failed(Error::Exhausted));
        };
        if cancel.load(Ordering::Acquire) || !self.owner.arm(context, cancel) {
            return Outcome::Discard;
        }
        if Instant::now() >= deadline {
            return Outcome::File(FileState::Failed(Error::Timeout));
        }
        let command = match match context.profile {
            ReaderProfile::Python3Isolated => command::command(&context.identity.path),
        } {
            Ok(command) => command,
            Err(error) => return Outcome::File(FileState::Failed(error)),
        };
        let mut channel = match self.connector.open(&context.authority, &command) {
            Ok(channel) => channel,
            Err(error) => return Outcome::File(FileState::Failed(error)),
        };
        let result = collect(&mut *channel, deadline, cancel);
        // Whatever happened, the channel ends with a receipt or the service
        // stops reading: an abort nobody proved is never followed by an exec.
        if !channel.end() {
            let mut slot = self.lock();
            slot.quarantined = true;
            // A request queued while this read ran is dropped, not sent.
            slot.drop_pending();
        }
        Outcome::File(match result {
            Ok(Some(bytes)) => parse(Some(&bytes)),
            Ok(None) => FileState::Missing,
            Err(error) => FileState::Failed(error),
        })
    }

    fn publish(&self, context: &ApprovedReadContext, cancel: &Arc<AtomicBool>, outcome: Outcome) {
        #[cfg(test)]
        {
            let hook = self
                .gate
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            if let Some(hook) = hook {
                hook();
            }
        }
        let mut slot = self.lock();
        if slot
            .running
            .as_ref()
            .is_some_and(|running| Arc::ptr_eq(running, cancel))
        {
            slot.running = None;
        }
        let current = !cancel.load(Ordering::Acquire) && self.owner.current(context);
        let (true, Outcome::File(file)) = (current, outcome) else {
            // Only this read's own Loading state is retired; a newer read keeps its own.
            if matches!(slot.model.state(), State::Loading(id) if id == &context.identity) {
                slot.model.cancel();
            }
            return;
        };
        let snapshot = Snapshot {
            identity: context.identity.clone(),
            file,
        };
        slot.model.complete(snapshot, Instant::now());
    }
}

/// The extra time a read through `jumps` jump hosts gets: the SDK's
/// `JUMP_ALLOWANCE` per jump (C2), on top of `TIMEOUT`.
pub(super) fn jump_allowance(jumps: usize) -> Duration {
    let jumps = u32::try_from(jumps).unwrap_or(u32::MAX);
    sheprd_client::ssh::JUMP_ALLOWANCE.saturating_mul(jumps)
}

/// The identity a result is for; exported for the tests' stale-reply cases.
#[cfg(test)]
pub(super) fn identity_of(status: &Status) -> Option<&super::Identity> {
    match &status.state {
        State::Loading(identity) => Some(identity),
        State::Finished(snapshot) => Some(&snapshot.identity),
        State::Disconnected => None,
    }
}

#[cfg(test)]
#[path = "service_tests.rs"]
mod tests;

#[cfg(all(test, not(target_os = "ios")))]
#[path = "routed_tests.rs"]
mod routed_tests;
