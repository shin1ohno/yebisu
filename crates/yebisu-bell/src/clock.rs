//! Time. Decisions use the monotonic clock; records and devices get wall time.

use std::{
    sync::Arc,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

/// Both clocks, replaceable in tests.
pub trait Clock: Send + Sync + 'static {
    /// Milliseconds since the Unix epoch, as this host believes.
    fn wall_ms(&self) -> u64;
    /// Milliseconds that never go back. Zero is this process's start.
    fn mono_ms(&self) -> u64;
}

pub type SharedClock = Arc<dyn Clock>;

/// The real clocks of this host.
#[derive(Debug)]
pub struct SystemClock(Instant);

impl SystemClock {
    pub fn shared() -> SharedClock {
        Arc::new(Self(Instant::now()))
    }
}

impl Clock for SystemClock {
    fn wall_ms(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| {
                u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
            })
    }

    fn mono_ms(&self) -> u64 {
        u64::try_from(self.0.elapsed().as_millis()).unwrap_or(u64::MAX)
    }
}
