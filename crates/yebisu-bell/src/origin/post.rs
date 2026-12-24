//! The way from an [`OriginHandle`](super::OriginHandle) to its origin.
//!
//! The owner task may wait for the disk for any time, and nobody waits that
//! long for a decision. What a person has given up must not happen later, when
//! they have already thought again. So each request to the owner task has one
//! [`Turn`]: either the owner task takes it, or whoever asked gives it up.

use super::OriginRequest;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::{
    sync::{mpsc, oneshot},
    time::{Instant, sleep_until},
};

#[derive(Clone, Debug)]
pub(super) enum Way {
    /// To whoever holds the other end, such as a link to another host.
    Queue(mpsc::Sender<OriginRequest>),
    /// To the owner task of this host.
    Owner {
        requests: mpsc::Sender<Posted>,
        /// How long a request may wait for its turn.
        patience: Duration,
    },
}

/// A request to the owner task.
#[derive(Debug)]
pub(super) struct Posted {
    pub request: OriginRequest,
    pub turn: Turn,
}

/// Why no result came back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NoResult {
    /// Nothing was done, and nothing will be.
    Refused,
    /// The origin had begun; how it ended is not known.
    Lost,
}

/// The right to act on one request. It is given away once.
#[derive(Clone, Debug)]
pub(super) struct Turn {
    posted: Instant,
    until: Instant,
    given: Arc<AtomicBool>,
}

impl Turn {
    pub(super) fn new(patience: Duration) -> Self {
        let posted = Instant::now();
        Self {
            posted,
            until: posted + patience,
            given: Arc::default(),
        }
    }

    /// For the origin, before it acts: `false` when nobody waits any more, and
    /// then the request must be dropped as if it had never come.
    pub(super) fn take(&self) -> bool {
        !self.is_over() && self.claim()
    }

    /// Whether the request is older than anybody waits.
    pub(super) fn is_over(&self) -> bool {
        Instant::now() >= self.until
    }

    pub(super) fn posted(&self) -> Instant {
        self.posted
    }

    fn claim(&self) -> bool {
        !self.given.swap(true, Ordering::AcqRel)
    }
}

/// Gives the turn up when whoever asked goes away.
struct Asking(Turn);

impl Drop for Asking {
    fn drop(&mut self) {
        self.0.claim();
    }
}

impl Way {
    /// Sends `request`, whose result comes over `reply`.
    pub(super) async fn send<T>(
        &self,
        request: OriginRequest,
        mut reply: oneshot::Receiver<T>,
    ) -> Result<T, NoResult> {
        let (requests, patience) = match self {
            Self::Queue(requests) => {
                requests.try_send(request).map_err(|_| NoResult::Refused)?;
                return reply.await.map_err(|_| NoResult::Lost);
            }
            Self::Owner { requests, patience } => (requests, *patience),
        };
        let asking = Asking(Turn::new(patience));
        let turn = asking.0.clone();
        requests
            .try_send(Posted { request, turn })
            .map_err(|_| NoResult::Refused)?;
        let heard = tokio::select! {
            biased;
            result = &mut reply => Some(result),
            () = sleep_until(asking.0.until) => None,
        };
        match heard {
            Some(Ok(result)) => Ok(result),
            // Dropped or too old. If its turn is still there, it never began.
            _ if asking.0.claim() => Err(NoResult::Refused),
            Some(Err(_)) => Err(NoResult::Lost),
            None => reply.await.map_err(|_| NoResult::Lost),
        }
    }
}

#[cfg(test)]
mod tests;
