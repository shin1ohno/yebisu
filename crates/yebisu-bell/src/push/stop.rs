//! How the planner calls back a push that has lost its purpose.

use std::future::pending;
use tokio::sync::watch;

/// Says that the question of a push has closed, or that its device is gone.
#[derive(Clone, Debug)]
pub(super) struct Stop(Option<watch::Receiver<bool>>);

impl Stop {
    /// Sending true, or dropping the sender, calls the push back.
    pub(super) fn new() -> (watch::Sender<bool>, Self) {
        let (sender, stop) = watch::channel(false);
        (sender, Self(Some(stop)))
    }

    /// For a push that stays right whatever happens to one question.
    pub(super) const fn never() -> Self {
        Self(None)
    }

    pub(super) fn is_requested(&self) -> bool {
        self.0
            .as_ref()
            .is_some_and(|stop| *stop.borrow() || stop.has_changed().is_err())
    }

    pub(super) async fn requested(&self) {
        match self.0.clone() {
            // An error means that the sender is gone, which says the same.
            Some(mut stop) => drop(stop.wait_for(|stop| *stop).await),
            None => pending().await,
        }
    }
}
