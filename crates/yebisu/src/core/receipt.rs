//! What the server has had of the keys sent so far, without a change to
//! Herdr: one cheap request behind the keys, never more than one at a time.
//!
//! The proof is the order. The worker queues a key's frame before it asks for
//! the request, the client writes its one queue first in, first out, and the
//! core reads the one byte stream from its start to its end. It cannot have
//! seen the request without every key counted in it, so the answer proves
//! that it had them. `typing_latency_tests.rs` checks both on a real core, for
//! a program that never reads its keys too. So it says nothing about the
//! program: whether that took the key, or what it draws, comes later or never.
//!
//! `terminal.get` for the terminal typed into is the request: herdr-core
//! answers it from memory. A core that does not offer it sends no receipts.
use super::backend::{Backend, answered};
use crate::live::Live;
use sheprd_core_client::Method;
use std::sync::{
    Arc, Condvar, Mutex, MutexGuard, PoisonError,
    atomic::{AtomicU64, Ordering},
};

/// Whether a session asks for receipts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ReceiptPlan {
    #[cfg_attr(not(test), default)]
    Ask,
    /// Test builds keep their wire traffic as written unless a test asks
    /// (like `status::PollPlan`).
    #[cfg(test)]
    #[default]
    Off,
}

#[derive(Default)]
struct State {
    /// `Command::Input`s the worker is done with, and where the last went.
    inputs: u64,
    address: String,
    /// `inputs` when the last request was made.
    asked: u64,
    stop: bool,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
    received: AtomicU64,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The next request to make: the inputs it proves and the terminal to
    /// ask about. `None` at the end.
    fn next(&self) -> Option<(u64, String)> {
        let mut state = self
            .changed
            .wait_while(self.state(), |state| {
                !state.stop && state.asked == state.inputs
            })
            .unwrap_or_else(PoisonError::into_inner);
        if state.stop {
            return None;
        }
        state.asked = state.inputs;
        Some((state.inputs, state.address.clone()))
    }

    /// The last request got no answer in time, on a connection that may
    /// still live: the same inputs are due again, also when no key follows.
    fn again(&self) {
        let received = self.received.load(Ordering::Acquire);
        self.state().asked = received;
    }
}

/// The worker's end. Dropping it ends the thread once its request, if one is
/// out, was answered or failed; the drop does not wait for that.
pub(super) struct Receipts(Option<Arc<Shared>>);

impl Receipts {
    /// Asks through `backend` and publishes `Live::received` in `inbox`.
    pub(super) fn start(plan: ReceiptPlan, backend: &Backend, inbox: &Arc<Mutex<Live>>) -> Self {
        if plan != ReceiptPlan::Ask || !backend.offers(Method::TerminalGet) {
            return Self(None);
        }
        let shared = Arc::new(Shared::default());
        let (thread, backend, inbox) = (Arc::clone(&shared), backend.clone(), Arc::clone(inbox));
        let spawned = std::thread::Builder::new()
            .name("yebisu-receipt".into())
            .spawn(crate::wake::inherit(move || {
                while let Some((inputs, address)) = thread.next() {
                    match backend.get(&address) {
                        Ok(_) => {}
                        // The terminal may have ended under the key.
                        Err(error) if answered(&error) => {}
                        // A stall outlasted the request, and the late answer
                        // is dropped. Each one waits its full time first.
                        Err(sheprd_core_client::Error::Timeout(_)) => {
                            thread.again();
                            continue;
                        }
                        // Nothing is proven; the next key asks again.
                        Err(_) => continue,
                    }
                    thread.received.store(inputs, Ordering::Release);
                    if let Ok(mut live) = inbox.lock() {
                        live.received = inputs;
                        live.dirty = true;
                    }
                    crate::wake::raise();
                }
            }));
        if let Err(error) = spawned {
            tracing::warn!(%error, "Herdr 2 input receipts");
            return Self(None);
        }
        Self(Some(shared))
    }

    /// The worker is done with `inputs` input commands so far, the last of
    /// them for the terminal `address`: their frames, if they had any, are in
    /// the queue. Asks unless a request is out, whose answer then makes the
    /// next one.
    pub(super) fn sent(&self, inputs: u64, address: &str) {
        let Some(shared) = &self.0 else { return };
        let mut state = shared.state();
        if state.inputs == inputs {
            return;
        }
        state.inputs = inputs;
        if state.address != address {
            state.address = address.to_owned();
        }
        drop(state);
        shared.changed.notify_one();
    }

    /// `Live::received` for a publication, read while the inbox is locked: a
    /// receipt is counted before it is put there, so neither side undoes it.
    pub(super) fn received(&self) -> u64 {
        self.0
            .as_ref()
            .map_or(0, |shared| shared.received.load(Ordering::Acquire))
    }
}

impl Drop for Receipts {
    fn drop(&mut self) {
        if let Some(shared) = &self.0 {
            shared.state().stop = true;
            shared.changed.notify_one();
        }
    }
}

#[cfg(all(test, unix))]
#[path = "receipt_tests.rs"]
mod tests;
