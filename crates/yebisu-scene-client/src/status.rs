//! What the person is told about the link.

use std::time::Instant;

use crate::Fault;

/// The state of a link. `Display` is one plain sentence.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    /// Dialling, or connected and waiting for the host's first word.
    #[default]
    Connecting,
    /// The host answers.
    Online,
    /// The last question to the host is still open. The picture may be old;
    /// input is still queued and sent.
    Stalled { since: Instant },
    /// The connection ended; the link dials again at `until`.
    Waiting {
        fault: Fault,
        /// Attempts that failed in a row, this one included.
        failed: u32,
        until: Instant,
    },
    /// Dialling again cannot help until the person has done something. The
    /// link waits for [`Link::retry`](crate::Link::retry).
    Failed(Fault),
    /// The app paused the link.
    Paused,
}

impl Status {
    /// Whether input can reach the host.
    pub fn is_connected(self) -> bool {
        matches!(self, Self::Online | Self::Stalled { .. })
    }

    /// Whole seconds until the next attempt, or since the host last answered.
    pub fn seconds(self, now: Instant) -> Option<u64> {
        let span = match self {
            Self::Waiting { until, .. } => until.saturating_duration_since(now),
            Self::Stalled { since } => now.saturating_duration_since(since),
            _ => return None,
        };
        Some(span.as_secs_f32().ceil() as u64)
    }
}

impl std::fmt::Display for Status {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Connecting => out.write_str("Connecting to the host."),
            Self::Online => out.write_str("Connected."),
            Self::Stalled { .. } => out.write_str("Waiting for the host."),
            Self::Waiting { fault, .. } => write!(out, "{fault} Trying again."),
            Self::Failed(fault) => write!(out, "{fault}"),
            Self::Paused => out.write_str("Paused."),
        }
    }
}
