//! One paste's lifetime, shared by the UI, the core worker, and its put call.
use sheprd_core_client::{Delivery, WriteGate};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use yebisu_parity::compose::SendFailure;

#[derive(Clone)]
pub(crate) struct PasteTicket {
    pub serial: u64,
    #[cfg(test)]
    pub test: Arc<TestHooks>,
    state: Arc<Mutex<TicketState>>,
}

enum TicketState {
    Pending,
    Queued(WriteGate),
    Cancelled,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cancellation {
    Unsent,
    Sent,
    Sending,
}
#[derive(Debug)]
pub(crate) struct Queued;

/// Why a paste did not go out: what the status line says, and what it means
/// for a message of the compose sheet.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{text}")]
pub(crate) struct PasteError {
    pub text: String,
    pub failure: SendFailure,
}

impl PasteError {
    pub fn new(failure: SendFailure, text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            failure,
        }
    }
    /// The pane, tab or connection is not the one of the paste any more.
    pub fn changed(text: &str) -> Self {
        Self::new(SendFailure::TargetChanged, text)
    }
}

impl PasteTicket {
    pub fn new(serial: u64) -> Self {
        Self {
            serial,
            #[cfg(test)]
            test: Arc::default(),
            state: Arc::new(Mutex::new(TicketState::Pending)),
        }
    }
    fn lock(&self) -> MutexGuard<'_, TicketState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
    pub fn pending(&self) -> bool {
        matches!(*self.lock(), TicketState::Pending)
    }
    pub fn fail(&self) {
        let mut state = self.lock();
        if matches!(*state, TicketState::Pending) {
            *state = TicketState::Failed;
        }
    }
    pub fn is_finished(&self) -> bool {
        match &*self.lock() {
            TicketState::Pending => false,
            TicketState::Queued(gate) => gate.is_finished(),
            _ => true,
        }
    }
    pub fn cancel(&self) -> Cancellation {
        let mut state = self.lock();
        match &*state {
            TicketState::Pending => {
                *state = TicketState::Cancelled;
                Cancellation::Unsent
            }
            TicketState::Queued(gate) => match gate.cancel() {
                Delivery::Written => Cancellation::Sent,
                Delivery::Writing => Cancellation::Sending,
                _ => Cancellation::Unsent,
            },
            _ => Cancellation::Unsent,
        }
    }
    pub fn delivery(&self) -> Option<Delivery> {
        match &*self.lock() {
            TicketState::Queued(gate) => Some(gate.state()),
            _ => None,
        }
    }
    pub fn queue(
        &self,
        send: impl FnOnce() -> Result<Option<WriteGate>, PasteError>,
    ) -> Result<Queued, PasteError> {
        let mut state = self.lock();
        if !matches!(*state, TicketState::Pending) {
            return Err(PasteError::changed("Paste cancelled: target changed"));
        }
        match send() {
            Ok(Some(gate)) => {
                *state = TicketState::Queued(gate);
                Ok(Queued)
            }
            Ok(None) => {
                *state = TicketState::Failed;
                Err(PasteError::new(
                    SendFailure::Disconnected,
                    "Paste failed: terminal ended",
                ))
            }
            Err(error) => {
                *state = TicketState::Failed;
                Err(error)
            }
        }
    }
}

#[cfg(test)]
#[derive(Default)]
pub(crate) struct TestHooks {
    pub timed_out: std::sync::atomic::AtomicBool,
    pub put_busy: std::sync::atomic::AtomicBool,
    pub input_busy: std::sync::atomic::AtomicBool,
    pub before_input: crate::core_mock::transport::Latch,
    pub notification: crate::core_mock::transport::Latch,
    pub ui_completion: crate::core_mock::transport::Latch,
}
