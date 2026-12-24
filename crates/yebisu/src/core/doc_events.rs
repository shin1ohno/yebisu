//! The `doc` events of a `default` connection, read on a thread of their own
//! (`herdr_doc_sync.rs`): the client's wait for events ends for events alone,
//! and the document's thread also waits for the worker's intents.
use super::{Backend, backend::Subscription, herdr_doc, signal::Signal};
use sheprd_core_client::event::Notice;
use std::{
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// How long one wait for events lasts before the thread sees that nobody
/// takes them any more. A stream that ends ends the wait at once.
const EVENT_WAIT: Duration = Duration::from_secs(20);

/// What the events since the last look said, the latest state only.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct News {
    /// The newest version of `herdr-app` an event named.
    pub(super) version: Option<u64>,
    /// Events were dropped: anything may have changed.
    pub(super) missed: bool,
    /// The stream ended; nothing follows.
    pub(super) ended: bool,
}

/// One open event stream.
pub(super) struct DocEvents {
    news: Arc<Mutex<News>>,
    closed: Arc<AtomicBool>,
}

fn locked(news: &Mutex<News>) -> MutexGuard<'_, News> {
    news.lock().unwrap_or_else(PoisonError::into_inner)
}

impl DocEvents {
    /// Subscribes, and raises `reader` for every change of the news from then
    /// on. `None` when the core or the system refused.
    pub(super) fn open(backend: &Backend, reader: &Signal) -> Option<Self> {
        let subscription = backend.subscribe().ok()?;
        let events = Self {
            news: Arc::default(),
            closed: Arc::default(),
        };
        let (news, closed) = (Arc::clone(&events.news), Arc::clone(&events.closed));
        let reader = reader.clone();
        std::thread::Builder::new()
            .name("yebisu-doc-news".into())
            .spawn(crate::wake::inherit(move || {
                follow(subscription, &news, &closed, &reader)
            }))
            .inspect_err(|error| tracing::warn!(%error, "Herdr 2 document events"))
            .ok()?;
        Some(events)
    }

    /// The news since the last call.
    pub(super) fn take(&self) -> News {
        std::mem::take(&mut *locked(&self.news))
    }
}

impl Drop for DocEvents {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Release);
    }
}

fn follow(
    mut subscription: Subscription,
    news: &Mutex<News>,
    closed: &AtomicBool,
    reader: &Signal,
) {
    while !closed.load(Ordering::Acquire) {
        let Ok(notices) = subscription.next(EVENT_WAIT) else {
            locked(news).ended = true;
            reader.raise();
            return;
        };
        let mut found = false;
        for notice in notices {
            match notice {
                Notice::Doc {
                    name,
                    machine: None,
                    version,
                    ..
                } if name == herdr_doc::NAME => {
                    let mut news = locked(news);
                    news.version = news.version.max(Some(version));
                    found = true;
                }
                Notice::Missed { .. } => {
                    locked(news).missed = true;
                    found = true;
                }
                _ => {}
            }
        }
        if found {
            reader.raise();
        }
    }
}
