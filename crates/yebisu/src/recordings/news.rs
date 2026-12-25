//! Tells the UI that a mailbox has something new, so that a first search
//! result need not wait for the 33 ms poll.
use std::{
    future::poll_fn,
    sync::{Mutex, PoisonError},
    task::{Poll, Waker},
};

/// One listener at a time: the app's task.
#[derive(Debug, Default)]
pub(crate) struct News {
    inner: Mutex<Inner>,
}

#[derive(Debug, Default)]
struct Inner {
    told: bool,
    waker: Option<Waker>,
}

impl News {
    /// Called by workers after they put something into a mailbox.
    pub(crate) fn tell(&self) {
        let waker = {
            let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
            inner.told = true;
            inner.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// Returns once something was told since the last return. Several tellings
    /// in between are one.
    pub(crate) async fn next(&self) {
        poll_fn(|context| {
            let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
            if std::mem::take(&mut inner.told) {
                return Poll::Ready(());
            }
            inner.waker = Some(context.waker().clone());
            Poll::Pending
        })
        .await;
    }
}
