//! Wakes the window for new output of the terminal it shows.
//!
//! The readers and the Herdr 2 workers store the latest state in the link's
//! mailbox. The 33 ms poll (`app.rs`) takes it for every host; a key's echo
//! and streaming text would wait for that poll, so the link of the terminal
//! on screen rings a one-slot bell as well, and the window takes that one
//! mailbox at once, then at most once per [`FRAME`]. Hidden hosts and an
//! inactive window keep to the poll.
use crate::{app::Smoke, live::Live};
use gpui::{Context, Task, Window};
use std::{
    future::poll_fn,
    sync::{
        Arc, Mutex, OnceLock, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    task::{Poll, Waker},
    time::Duration,
};

/// One frame of a 120 Hz display: the shortest time between two takes.
pub(crate) const FRAME: Duration = Duration::from_millis(8);

/// A window's bell: rung any number of times, it is heard once.
#[derive(Default)]
struct Bell {
    rung: AtomicBool,
    listener: Mutex<Option<Waker>>,
}

impl Bell {
    fn ring(&self) {
        self.rung.store(true, Ordering::Release);
        let listener = self
            .listener
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(listener) = listener {
            listener.wake();
        }
    }

    /// Waits for a ring; for one task, on the UI thread.
    async fn heard(&self) {
        poll_fn(|cx| {
            // Before the slot is read, so a ring in between is not lost. The
            // UI thread does not wait for a reader that is ringing now.
            match self.listener.try_lock() {
                Ok(mut listener) => *listener = Some(cx.waker().clone()),
                Err(_) => cx.waker().wake_by_ref(),
            }
            if self.rung.swap(false, Ordering::AcqRel) {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        })
        .await;
    }
}

/// A link's way to its window. Shared by the link and each mailbox it had.
#[derive(Default)]
pub(crate) struct Output {
    window: OnceLock<Arc<Bell>>,
    shown: AtomicBool,
}

impl Output {
    /// The mailbox has a new state. Call it with the mailbox released: the
    /// window only tries its lock.
    pub(crate) fn stored(&self) {
        if self.shown.load(Ordering::Acquire)
            && let Some(bell) = self.window.get()
        {
            bell.ring();
        }
    }

    /// The link's terminal is not on screen: only the poll reads it.
    pub(crate) fn hide(&self) {
        self.shown.store(false, Ordering::Release);
    }

    #[cfg(test)]
    pub(crate) fn shown(&self) -> bool {
        self.shown.load(Ordering::Acquire)
    }
}

/// Replaces the state of a worker's mailbox, which keeps its link to the
/// window, and rings. `before` runs first, under the mailbox's lock.
pub(crate) fn publish(inbox: &Mutex<Live>, mut live: Live, before: impl FnOnce()) {
    let Ok(mut inbox) = inbox.lock() else {
        return;
    };
    before();
    let output = Arc::clone(&inbox.output);
    live.output = Arc::clone(&output);
    // Copies and questions not yet taken: the newer view keeps them.
    let newer = std::mem::replace(&mut live.clipboard, std::mem::take(&mut inbox.clipboard));
    live.clipboard.extend(newer);
    let mut asks = std::mem::take(&mut inbox.clipboard_asks);
    std::mem::swap(&mut live.clipboard_asks, &mut asks);
    asks.retain(|pane| !live.clipboard_asks.contains(pane));
    live.clipboard_asks.extend(asks);
    *inbox = live;
    drop(inbox);
    output.stored();
}

/// The window's side: its bell, and the task that listens while it lives.
pub(crate) struct OutputWake {
    bell: Arc<Bell>,
    /// GPUI's test scheduler refuses a wake from a reader's thread, so a
    /// test build leaves the output to the poll unless the test asks.
    #[cfg(test)]
    pub(crate) in_tests: bool,
    _listener: Task<()>,
}

impl OutputWake {
    pub(crate) fn new(cx: &mut Context<Smoke>) -> Self {
        let bell = Arc::<Bell>::default();
        let heard = Arc::clone(&bell);
        let listener = cx.spawn(async move |weak, cx| {
            loop {
                heard.heard().await;
                if weak
                    .update(cx, |this, cx| this.take_shown_output(cx))
                    .is_err()
                {
                    break;
                }
                cx.background_executor().timer(FRAME).await;
            }
        });
        Self {
            bell,
            #[cfg(test)]
            in_tests: false,
            _listener: listener,
        }
    }
}

impl Smoke {
    /// The terminal is drawn: its link rings while the window is in front.
    pub(crate) fn listen_to_shown_output(&self, window: &Window) {
        #[cfg(test)]
        if !self.output.in_tests {
            return;
        }
        let output = &self.terminal.link.output;
        if window.is_window_active() {
            let _ = output.window.set(Arc::clone(&self.output.bell));
            output.shown.store(true, Ordering::Release);
        } else {
            output.hide();
        }
    }
}

#[cfg(test)]
#[path = "output_wake_tests.rs"]
mod tests;
