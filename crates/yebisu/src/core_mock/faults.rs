//! What a test makes the mock core do wrong: refuse a request, or end a
//! terminal's stream while the terminal lives on under a new process.
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

#[derive(Default)]
struct State {
    /// By method and terminal; an empty terminal is every one.
    refused: BTreeMap<(String, String), String>,
    closing: Vec<(String, Value)>,
    pids: BTreeMap<String, i32>,
    paints: BTreeMap<String, String>,
}

/// Shared by every connection to one `Host`.
#[derive(Clone, Default)]
pub(crate) struct Faults(Arc<Mutex<State>>);

impl Faults {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `method` for `terminal` ("": any) is refused with `message` from now on.
    pub(crate) fn refuse(&self, method: &str, terminal: &str, message: &str) {
        self.lock()
            .refused
            .insert((method.into(), terminal.into()), message.into());
    }

    pub(crate) fn allow(&self, method: &str, terminal: &str) {
        self.lock()
            .refused
            .remove(&(method.into(), terminal.into()));
    }

    /// The streams of `terminal` close for `reason`; it stays as it is.
    pub(crate) fn close_streams(&self, terminal: &str, reason: &str) {
        let close = json!({"reason": reason});
        self.lock().closing.push((terminal.into(), close));
    }

    /// The same after the program of `terminal` ended with `code`.
    pub(crate) fn exit_streams(&self, terminal: &str, code: i32) {
        let close = json!({"reason": "exited", "exit_code": code});
        self.lock().closing.push((terminal.into(), close));
    }

    /// The process of `terminal` from now on, and what an attach paints.
    pub(crate) fn runs(&self, terminal: &str, pid: i32, paint: &str) {
        let mut state = self.lock();
        state.pids.insert(terminal.into(), pid);
        state.paints.insert(terminal.into(), paint.into());
    }

    pub(super) fn refusal(&self, method: &str, params: &Value) -> Option<Value> {
        let state = self.lock();
        let terminal = params["terminal"].as_str().unwrap_or_default();
        let message = [terminal, ""]
            .iter()
            .find_map(|name| state.refused.get(&(method.into(), (*name).into())))?;
        Some(json!({"code": -32000, "message": message, "data": {"kind": "failed"}}))
    }

    pub(super) fn take_closing(&self) -> Vec<(String, Value)> {
        std::mem::take(&mut self.lock().closing)
    }

    pub(super) fn pid(&self, terminal: &str) -> i32 {
        self.lock().pids.get(terminal).copied().unwrap_or(100)
    }

    pub(super) fn paint(&self, terminal: &str) -> Option<String> {
        self.lock().paints.get(terminal).cloned()
    }
}
