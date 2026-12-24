//! One thread's wait for anything that concerns it: commands, bytes, a
//! document read, a finished upload, the end. Every source keeps its own
//! bounded queue or latest-state mailbox and raises the thread's signal after
//! filling it; the thread lowers the signal and then reads all of them, so
//! what comes in meanwhile raises it again and nothing is missed.
use std::{
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    time::Instant,
};

/// A raised flag that wakes the one thread waiting for it.
#[derive(Clone, Default)]
pub(crate) struct Signal(Arc<Shared>);

#[derive(Default)]
struct Shared {
    raised: Mutex<bool>,
    changed: Condvar,
}

impl Signal {
    fn raised(&self) -> MutexGuard<'_, bool> {
        self.0.raised.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Any thread, after what it announces is in place. Never waits.
    pub(crate) fn raise(&self) {
        let mut raised = self.raised();
        if !std::mem::replace(&mut *raised, true) {
            drop(raised);
            self.0.changed.notify_one();
        }
    }

    /// Waits until the signal is raised, or until `until`, and lowers it.
    /// True when it was raised.
    pub(crate) fn wait_until(&self, until: Instant) -> bool {
        let mut raised = self.raised();
        while !*raised {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            raised = self
                .0
                .changed
                .wait_timeout(raised, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        *raised = false;
        true
    }
}

#[cfg(test)]
#[path = "signal_tests.rs"]
mod tests;
