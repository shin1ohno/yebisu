//! Wakes the UI's event loop (`event_loop.rs`) from any thread, so nothing
//! has to look on an interval whether another thread left something.
//!
//! A worker publishes, releases its lock and calls [`raise`]. Which loop that
//! reaches follows from the thread: `Smoke::new` gives the UI thread its
//! [`Wake`], and a thread started with [`inherit`] raises the one of the
//! thread that started it. A thread without either raises nothing, so work on
//! an executor's or the system's threads takes [`current`] along.
use std::{
    cell::RefCell,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    task::{Context, Poll, Waker},
};

/// One event loop's wake-up call. Clones wake the same loop.
#[derive(Clone, Default)]
pub(crate) struct Wake(Arc<Shared>);

#[derive(Default)]
struct Shared {
    /// Raised since the loop last looked.
    pending: AtomicBool,
    /// The loop, while it waits.
    waker: Mutex<Option<Waker>>,
}

impl Wake {
    /// Asks for one pass of the loop. Any number of calls before that pass
    /// starts ask for the same one. Never waits for the UI thread. Call it
    /// after the lock over what changed is released, or the pass may find it
    /// still held.
    pub(crate) fn raise(&self) {
        if self.0.pending.swap(true, Ordering::AcqRel) {
            return;
        }
        let waker = self
            .0
            .waker
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// Ready once raised. The waker is registered before the flag is read: a
    /// raise that comes between the two finds it, one before both is read.
    pub(crate) fn poll_raised(&self, cx: &mut Context<'_>) -> Poll<()> {
        self.register(cx.waker());
        if self.lower() {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    }

    fn register(&self, waker: &Waker) {
        *self.0.waker.lock().unwrap_or_else(PoisonError::into_inner) = Some(waker.clone());
    }

    /// Forgets what was raised so far; whether anything was. The loop calls
    /// it right before a pass: that pass sees all of it, and a raise during
    /// the pass counts again.
    pub(crate) fn lower(&self) -> bool {
        self.0.pending.swap(false, Ordering::AcqRel)
    }
}

thread_local! {
    static CURRENT: RefCell<Wake> = RefCell::default();
}

/// Makes `wake` this thread's.
pub(crate) fn install(wake: Wake) {
    // Fails only while the thread is being torn down, with nobody to wake.
    let _ = CURRENT.try_with(|current| current.replace(wake));
}

/// This thread's wake, for work that finishes on a thread not started with
/// [`inherit`]: an executor's task, a system callback.
pub(crate) fn current() -> Wake {
    CURRENT
        .try_with(|current| current.borrow().clone())
        .unwrap_or_default()
}

/// Raises this thread's wake (`Wake::raise`).
pub(crate) fn raise() {
    current().raise();
}

/// Runs the pollers once more, spaced as any pass, for one that found a
/// mailbox locked. Its holder mostly raises when done, but not each does: a
/// paste being encoded or the display check of a notification only reads it.
pub(crate) fn retry() {
    raise();
}

/// The body of a worker thread that raises the wake of the thread calling
/// this. It is raised once more when the body has returned or panicked and
/// everything it owned is dropped, so whoever waits for the thread to end, or
/// for its channel to close, needs no interval either.
pub(crate) fn inherit<T>(body: impl FnOnce() -> T) -> impl FnOnce() -> T {
    let wake = current();
    move || {
        let _ended = Ended(wake.clone());
        install(wake);
        body()
    }
}

struct Ended(Wake);

impl Drop for Ended {
    fn drop(&mut self) {
        self.0.raise();
    }
}

#[cfg(test)]
#[path = "wake_tests.rs"]
pub(crate) mod tests;
