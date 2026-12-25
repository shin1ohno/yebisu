//! Every duration of a link, so tests can make them short.

use std::time::Duration;

/// Each wait after a failed attempt is twice the one before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    /// Between two pings.
    pub ping: Duration,
    /// An unanswered ping this old shows as [`Status::Stalled`](crate::Status::Stalled).
    pub stalled: Duration,
    /// Without a byte from the host for this long, the connection is dead.
    pub silent: Duration,
    /// Before the first new attempt.
    pub first_wait: Duration,
    /// The longest wait between two attempts.
    pub longest_wait: Duration,
    /// A connection that lived this long starts the waits over.
    pub stable: Duration,
    /// How long the link waits to hear why a connection ended: for the
    /// host's last words when nothing can be sent any more, and for the
    /// connector when the host ended the stream.
    pub verdict: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            ping: Duration::from_secs(5),
            stalled: Duration::from_secs(3),
            silent: Duration::from_secs(15),
            first_wait: Duration::from_secs(1),
            longest_wait: Duration::from_secs(30),
            stable: Duration::from_secs(20),
            verdict: Duration::from_secs(2),
        }
    }
}

impl Timing {
    /// The wait after `failed` attempts in a row.
    pub fn wait_after(&self, failed: u32) -> Duration {
        let doublings = failed.saturating_sub(1).min(16);
        self.first_wait
            .saturating_mul(1 << doublings)
            .min(self.longest_wait)
    }
}
