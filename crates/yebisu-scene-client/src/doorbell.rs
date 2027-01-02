//! Wakes the UI when something arrived, without a poll and without a queue: a
//! second ring before the first is heard adds nothing.

use std::{
    future::{Future, poll_fn},
    sync::{Arc, Mutex, PoisonError},
    task::{Poll, Waker},
};

/// The UI's end. One task waits on it; the last one that waits is woken.
#[derive(Clone, Debug, Default)]
pub struct Doorbell {
    bell: Arc<Mutex<Bell>>,
}

#[derive(Debug, Default)]
struct Bell {
    rung: bool,
    removed: bool,
    waiting: Option<Waker>,
}

impl Doorbell {
    /// Waits for news; false once the link is gone and no news will come.
    ///
    /// ```ignore
    /// while bell.rung().await {
    ///     surface.update(cx, |surface, cx| surface.take_news(cx))?;
    /// }
    /// ```
    pub fn rung(&self) -> impl Future<Output = bool> + '_ {
        poll_fn(|context| {
            let mut bell = self.lock();
            if std::mem::take(&mut bell.rung) {
                return Poll::Ready(true);
            }
            if bell.removed {
                return Poll::Ready(false);
            }
            bell.waiting = Some(context.waker().clone());
            Poll::Pending
        })
    }

    pub(crate) fn ring(&self) {
        self.wake(|bell| bell.rung = true);
    }

    pub(crate) fn remove(&self) {
        self.wake(|bell| {
            bell.rung = false;
            bell.removed = true;
        });
    }

    fn wake(&self, change: impl FnOnce(&mut Bell)) {
        let mut bell = self.lock();
        change(&mut bell);
        let waiting = bell.waiting.take();
        // The waker is foreign code: never call it with the lock held.
        drop(bell);
        if let Some(waiting) = waiting {
            waiting.wake();
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Bell> {
        self.bell.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
