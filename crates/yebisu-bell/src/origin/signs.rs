//! What the program outside the owner task has to know of it: whether it has
//! begun, and how many questions it could not keep.

use std::sync::atomic::{AtomicU64, Ordering};
use tokio::sync::watch;

#[derive(Debug, Default)]
pub struct Signs {
    begun: watch::Sender<bool>,
    without_room: AtomicU64,
}

impl Signs {
    pub(super) fn has_begun(&self) {
        self.begun.send_replace(true);
    }

    /// Waits until the first lines of this run are in the record.
    pub async fn begun(&self) {
        // The sender is this very value, so it cannot be gone.
        let _ = self.begun.subscribe().wait_for(|begun| *begun).await;
    }

    pub(super) fn no_room(&self) {
        self.without_room.fetch_add(1, Ordering::Relaxed);
    }

    /// Questions of this run that no device shows because too many were open.
    pub fn without_room(&self) -> u64 {
        self.without_room.load(Ordering::Relaxed)
    }
}
