//! Holds `terminal.run` for tests: a request a slow host has taken and not
//! answered yet, while every other request is still served.
use sheprd_core_client::frame::Frame;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

#[derive(Default)]
struct State {
    held: bool,
    waiting: usize,
}

/// Shared by every connection to one mock host, like its documents.
#[derive(Clone, Default)]
pub(crate) struct RunHold(Arc<Mutex<State>>);

impl RunHold {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// From now on a `terminal.run` gets no answer, and starts no terminal,
    /// until `release`.
    pub(crate) fn hold(&self) {
        self.lock().held = true;
    }

    pub(crate) fn release(&self) {
        self.lock().held = false;
    }

    /// The `terminal.run`s taken and not answered.
    pub(crate) fn waiting(&self) -> usize {
        self.lock().waiting
    }

    /// The peer's side: whether this `terminal.run` waits.
    pub(super) fn claim(&self) -> bool {
        let mut state = self.lock();
        state.waiting += usize::from(state.held);
        state.held
    }

    /// The peer's side: the request to serve now that the hold is over.
    pub(super) fn released(&self, frame: &mut Option<Frame>) -> Option<Frame> {
        let mut state = self.lock();
        if state.held {
            return None;
        }
        let frame = frame.take()?;
        state.waiting = state.waiting.saturating_sub(1);
        Some(frame)
    }
}
