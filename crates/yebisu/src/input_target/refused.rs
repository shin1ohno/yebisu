//! Input the transport had accepted and could not deliver.
use std::sync::atomic::{AtomicU32, Ordering};
use yebisu_input::Why;

/// Counts by reason, filled by a worker and emptied by the UI's poll. Never
/// what was typed.
#[derive(Default)]
pub(crate) struct Refusals([AtomicU32; Why::ALL.len()]);

impl Refusals {
    pub(crate) fn note(&self, why: Why) {
        for (count, of) in self.0.iter().zip(Why::ALL) {
            if of == why {
                count.fetch_add(1, Ordering::AcqRel);
            }
        }
    }
    /// What was refused since the last call.
    pub(crate) fn take(&self) -> Vec<(Why, u32)> {
        self.0
            .iter()
            .zip(Why::ALL)
            .map(|(count, why)| (why, count.swap(0, Ordering::AcqRel)))
            .filter(|(_, count)| *count > 0)
            .collect()
    }
}

/// What the status line says.
pub(crate) fn text(why: Why) -> &'static str {
    match why {
        Why::NoCursor => "Not typed: no terminal is ready",
        Why::TerminalGone => "Not typed: its terminal is gone",
        Why::SwitchFailed => "Not typed: the switch did not happen",
        Why::FieldClosed => "Not typed: its field is closed",
        Why::FieldRefused => "Not typed: the field does not take it",
        Why::QueueFull => "Not typed: too much is waiting for the terminal",
    }
}
