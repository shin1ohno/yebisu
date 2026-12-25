//! How many answers came that no paired device had signed, or that were none.
//! Whoever reaches the port can send them, so the record gets their number and
//! not a line for each.

use crate::hub::SharedRecord;
use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};
use tokio::sync::Notify;
use yebisu_bell_core::record::Event;

/// The first ones are gathered this long, because they rarely come alone.
const GATHER: Duration = Duration::from_secs(60);
/// The least time between two lines.
const PAUSE: Duration = Duration::from_secs(60 * 60);

#[derive(Debug, Default)]
pub(crate) struct Strangers {
    count: AtomicU64,
    came: Notify,
}

impl Strangers {
    pub(super) fn another(&self) {
        self.count.fetch_add(1, Ordering::Relaxed);
        self.came.notify_one();
    }

    /// The line for those nobody has written down yet.
    pub(super) fn line(&self) -> Option<Event> {
        let count = self.count.swap(0, Ordering::Relaxed);
        (count > 0).then_some(Event::RefusedUnsigned { count })
    }

    /// Writes the lines until it is dropped.
    pub(super) async fn run(&self, record: &SharedRecord) {
        loop {
            self.came.notified().await;
            tokio::time::sleep(GATHER).await;
            let Some(line) = self.line() else { continue };
            // A record that takes no lines hands over no answers either, and
            // `status` says so. This number is lost then.
            let _ = record.write(vec![line]).await;
            tokio::time::sleep(PAUSE).await;
        }
    }
}
