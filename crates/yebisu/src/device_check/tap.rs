//! Where the app hands events to a running session.
//!
//! Taps sit in input callbacks and in the practice hosts' threads, so recording
//! never blocks: a full queue drops the event and counts it, and the session
//! writes the count as `lost`, over which no claim passes.
use std::{
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{Receiver, SyncSender, TrySendError, sync_channel},
    },
    time::Instant,
};
use yebisu_check::event::Event;

/// Events waiting for the next poll (33 ms). Holding an arrow key while output
/// scrolls makes fewer than 100.
const QUEUE: usize = 4096;

struct Open {
    sender: SyncSender<(Instant, Event)>,
    id: u64,
    #[cfg(test)]
    thread: std::thread::ThreadId,
}

static OPEN: Mutex<Option<Open>> = Mutex::new(None);
static LOST: AtomicU64 = AtomicU64::new(0);
static NEXT: AtomicU64 = AtomicU64::new(1);
/// Text was composed in this process while a tape ran: a session's build has one
/// from its launch on.
static COMPOSED: AtomicBool = AtomicBool::new(false);

fn open() -> std::sync::MutexGuard<'static, Option<Open>> {
    OPEN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The time on the record's clock. Only a scripted hand in a process of its own
/// ever moves it on instead of waiting (`tests::skip`).
pub(crate) fn now() -> Instant {
    #[cfg(test)]
    return Instant::now() + tests::skipped();
    #[cfg(not(test))]
    Instant::now()
}

/// The session's end of the queue. Dropping it stops the recording.
pub(crate) struct Tape {
    events: Receiver<(Instant, Event)>,
    id: u64,
}

impl Tape {
    /// Starts recording; an older tape gets nothing more.
    pub(crate) fn start() -> Self {
        let (sender, events) = sync_channel(QUEUE);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        LOST.store(0, Ordering::Release);
        *open() = Some(Open {
            sender,
            id,
            #[cfg(test)]
            thread: std::thread::current().id(),
        });
        Self { events, id }
    }

    /// What was recorded since the last call, in order, with a `lost` event
    /// last when some did not fit.
    pub(crate) fn take(&self) -> Vec<(Instant, Event)> {
        let mut events: Vec<_> = self.events.try_iter().collect();
        let count = LOST.swap(0, Ordering::AcqRel);
        if count > 0 {
            events.push((now(), Event::Lost { count }));
        }
        events
    }
}

impl Drop for Tape {
    fn drop(&mut self) {
        let mut open = open();
        if open.as_ref().is_some_and(|open| open.id == self.id) {
            *open = None;
        }
    }
}

/// The tape that records now. A recorder compares it to learn that a new one
/// began and wants every fact again.
pub(crate) fn running() -> Option<u64> {
    let open = open();
    let open = open.as_ref()?;
    // Tests share the process: the views of the others are none of its app.
    #[cfg(test)]
    if open.thread != std::thread::current().id() {
        return None;
    }
    Some(open.id)
}

/// Whether a session records now, asked from any thread.
pub(crate) fn recording() -> bool {
    open().is_some()
}

/// Whether text was composed since the app was started.
pub(crate) fn composed() -> bool {
    COMPOSED.load(Ordering::Acquire)
}

/// Records what `event` returns while a session runs. Any thread; never blocks
/// on a full queue.
pub(crate) fn record(event: impl FnOnce() -> Event) {
    let open = open();
    let Some(open) = open.as_ref() else {
        return;
    };
    let event = event();
    if matches!(&event, Event::Mark { text, .. } if !text.is_empty()) {
        COMPOSED.store(true, Ordering::Release);
    }
    match open.sender.try_send((now(), event)) {
        Ok(()) | Err(TrySendError::Disconnected(_)) => {}
        Err(TrySendError::Full(_)) => {
            LOST.fetch_add(1, Ordering::AcqRel);
        }
    }
}

#[cfg(test)]
#[path = "tap_tests.rs"]
pub(crate) mod tests;
