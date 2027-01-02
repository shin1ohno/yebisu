use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::evidence::{Evidence, Finding, Micros};

/// Milliseconds that rounding alone can make of two clocks.
const ROUNDING: u64 = 2;

/// The one place where all parts of a run write down what they see, with the
/// run's single clock.
pub struct Book {
    start: Instant,
    base_ms: u64,
    clock_moved_ms: AtomicU64,
    evidence: Mutex<Evidence>,
}

impl Book {
    pub fn new(schedule: &str) -> Self {
        let (start, base_ms) = (Instant::now(), unix_ms());
        Self {
            start,
            base_ms,
            clock_moved_ms: AtomicU64::new(0),
            evidence: Mutex::new(Evidence {
                schedule: schedule.to_owned(),
                base_ms,
                ..Evidence::default()
            }),
        }
    }

    /// Looks at the wall clock too: whoever notes a time may later be compared
    /// with the record, which has the wall clock only.
    pub fn now(&self) -> Micros {
        let before = self.start.elapsed();
        let wall_ms = unix_ms();
        let now = self.start.elapsed();
        // A machine that paused in between has not moved its clock.
        if now.saturating_sub(before) < Duration::from_millis(1) {
            let moved = wall_ms.abs_diff(self.base_ms.saturating_add(millis(before)));
            if moved > ROUNDING {
                self.clock_moved_ms.fetch_max(moved, Ordering::Relaxed);
            }
        }
        u64::try_from(now.as_micros()).unwrap_or(u64::MAX)
    }

    /// Runs `change` on the evidence. Keep it short: every part waits for it.
    pub fn with<R>(&self, change: impl FnOnce(&mut Evidence) -> R) -> R {
        let mut evidence = self.evidence.lock().unwrap_or_else(PoisonError::into_inner);
        evidence.clock_moved_ms = self.clock_moved_ms.load(Ordering::Relaxed);
        change(&mut evidence)
    }

    pub fn find(&self, finding: Finding) {
        self.with(|evidence| evidence.findings.push(finding));
    }

    pub fn take(&self) -> Evidence {
        self.with(std::mem::take)
    }
}

fn millis(time: Duration) -> u64 {
    u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
}

pub fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| u64::try_from(elapsed.as_millis()).ok())
        .unwrap_or_default()
}
