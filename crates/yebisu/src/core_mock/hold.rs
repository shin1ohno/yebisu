//! Holds `terminal.run` for tests: a request a slow host has taken and not
//! answered yet, while every other request is still served. Refuses a method
//! as well, when a test wants a host that says no.
use serde_json::Value;
use sheprd_core_client::frame::Frame;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

#[derive(Default)]
struct State {
    held: bool,
    waiting: usize,
    refused: Option<(&'static str, Value)>,
    /// Terminals another client ended, whose streams are still open.
    killed: Vec<String>,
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

    /// From now on every `method` is answered with `error` and changes
    /// nothing.
    pub(crate) fn refuse(&self, method: &'static str, error: Value) {
        self.lock().refused = Some((method, error));
    }

    /// The host says no to nothing any more.
    pub(crate) fn serve(&self) {
        self.lock().refused = None;
    }

    /// Another client ended `address`: every stream of it closes.
    pub(super) fn kill(&self, address: &str) {
        self.lock().killed.push(address.to_owned());
    }

    /// The peer's side: the terminals of `attached` whose stream closes now.
    pub(super) fn killed(&self, attached: &[String]) -> Vec<String> {
        let mut state = self.lock();
        let killed = std::mem::take(&mut state.killed);
        let (ours, others) = killed
            .into_iter()
            .partition(|address| attached.contains(address));
        state.killed = others;
        ours
    }

    /// The peer's side: the error this request is answered with.
    pub(super) fn refusal(&self, method: &str) -> Option<Value> {
        let state = self.lock();
        let (refused, error) = state.refused.as_ref()?;
        (*refused == method).then(|| error.clone())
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
