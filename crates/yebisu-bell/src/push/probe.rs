//! Looks for the way to Apple while questions wait because there is none: a hub
//! that woke up, or changed its network, has one again within seconds. A look is
//! a bare connection, which costs Apple nothing, writes no line, and is then
//! there for the push.

use crate::apns::{Host, Sender};
use std::{sync::Arc, time::Duration};
use tokio::{task::JoinSet, time::Instant};

/// Between two looks, by how many there were. An outage of a minute is found
/// over within two seconds, and one of a night costs little.
const EVERY: [(u32, Duration); 2] = [(10, Duration::from_secs(1)), (40, Duration::from_secs(2))];
const THEN: Duration = Duration::from_secs(5);

#[derive(Debug, Default)]
pub(super) struct Probe {
    looking: JoinSet<bool>,
    looks: u32,
    next: Option<Instant>,
}

impl Probe {
    /// Starts the next look when it is due. `waits` names the environment that a
    /// push waits for.
    pub(super) fn look(&mut self, waits: Option<Host>, apns: Option<&Arc<Sender>>, now: Instant) {
        let (Some(environment), Some(apns)) = (waits, apns) else {
            self.looks = 0;
            self.next = None;
            return;
        };
        if !self.looking.is_empty() {
            return;
        }
        let pause = self.pause();
        let next = *self.next.get_or_insert_with(|| now + pause);
        if next > now {
            return;
        }
        self.looks = self.looks.saturating_add(1);
        self.next = None;
        let apns = Arc::clone(apns);
        self.looking
            .spawn(async move { apns.is_reachable(environment).await });
    }

    fn pause(&self) -> Duration {
        let mut left = self.looks;
        for (count, pause) in EVERY {
            match left.checked_sub(count) {
                Some(more) => left = more,
                None => return pause,
            }
        }
        THEN
    }

    pub(super) fn next_wake(&self) -> Option<Instant> {
        self.next
    }

    /// Waits for the end of a look; `true` when there is a way.
    pub(super) async fn found(&mut self) -> bool {
        match self.looking.join_next().await {
            Some(found) => found.unwrap_or(false),
            None => std::future::pending().await,
        }
    }
}
