//! Esc to a Herdr 1 agent that need not be focused, for the Inbox and its
//! row swipe. The daemon addresses input by pane, so no focus moves.
use super::Link;
use std::sync::TryLockError;

/// What became of the request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Escape {
    Sent,
    /// The reader holds the mailbox: ask again on the next tick.
    Busy,
}

impl Link {
    /// Sends one Esc to `pane` if this is still the connection
    /// (`generation`) and the daemon (`boot`) the row was drawn from, and
    /// the newest snapshot still has the pane.
    pub(crate) fn send_escape(
        &self,
        boot: &str,
        generation: u64,
        pane: &str,
    ) -> crate::Result<Escape> {
        let stale = || crate::Error::Ssh("The agent's row changed; Esc not sent".into());
        if self.generation != generation {
            return Err(stale());
        }
        let live = match self.inbox.try_lock() {
            Ok(live) => live,
            Err(TryLockError::WouldBlock) => return Ok(Escape::Busy),
            Err(TryLockError::Poisoned(_)) => return Err(stale()),
        };
        let newest = live.pending_snapshot.as_ref().or(live.snapshot.as_ref());
        let there = newest.is_some_and(|snapshot| {
            snapshot.boot_id == boot && snapshot.agents.iter().any(|a| a.pane_id == pane)
        });
        if !live.connected || !there {
            return Err(stale());
        }
        let handle = self.handle.as_ref().ok_or_else(stale)?;
        handle
            .send_input(boot, pane, [crate::core::escape::key()])
            .map_err(|error| crate::Error::Ssh(error.to_string()))?;
        Ok(Escape::Sent)
    }
}
