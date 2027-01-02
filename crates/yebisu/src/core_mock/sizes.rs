//! The size of each terminal of the private core peer, as a real core keeps
//! it: the last one an active viewer set, listed with the terminal, with
//! every attach and Resize frame that asked for one in order.
#![cfg_attr(not(test), allow(dead_code))]
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

/// A terminal nobody sized yet.
const SPAWNED: (u16, u16) = (80, 24);

/// One request to size `terminal`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Sent {
    pub(crate) terminal: String,
    pub(crate) size: (u16, u16),
    pub(crate) attach: bool,
}

#[derive(Default)]
struct State {
    now: BTreeMap<String, (u16, u16)>,
    #[cfg(test)]
    sent: Vec<Sent>,
    /// The terminals keep their sizes whatever a client asks for.
    #[cfg(test)]
    kept: bool,
}

/// Shared by every connection of a [`super::Host`].
#[derive(Clone, Default)]
pub(crate) struct Store(Arc<Mutex<State>>);

impl Store {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `terminal` was `size` before this client came.
    pub(crate) fn set(&self, terminal: &str, size: (u16, u16)) {
        self.lock().now.insert(terminal.to_owned(), size);
    }

    pub(crate) fn of(&self, terminal: &str) -> (u16, u16) {
        self.lock().now.get(terminal).copied().unwrap_or(SPAWNED)
    }

    /// An active viewer asked for `size`.
    pub(super) fn ask(&self, terminal: &str, size: (u16, u16), attach: bool) {
        let mut state = self.lock();
        #[cfg(test)]
        let kept = state.kept;
        #[cfg(not(test))]
        let kept = false;
        if !kept {
            state.now.insert(terminal.to_owned(), size);
        }
        #[cfg(test)]
        state.sent.push(Sent {
            terminal: terminal.to_owned(),
            size,
            attach,
        });
        #[cfg(not(test))]
        let _ = attach;
    }

    /// Everything asked for `terminal`, oldest first.
    #[cfg(test)]
    pub(crate) fn sent(&self, terminal: &str) -> Vec<Sent> {
        let mut sent = self.lock().sent.clone();
        sent.retain(|sent| sent.terminal == terminal);
        sent
    }

    /// From now on only `set` changes a size.
    #[cfg(test)]
    pub(crate) fn keep(&self) {
        self.lock().kept = true;
    }

    /// Forgets what was asked for; the terminals keep their sizes.
    #[cfg(test)]
    pub(crate) fn clear(&self) {
        self.lock().sent.clear();
    }
}
