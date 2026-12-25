use std::sync::{Mutex, PoisonError};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use crate::evidence::{Evidence, Finding, Micros};

/// The one place where all parts of a run write down what they see, with the
/// run's single clock.
pub struct Book {
    start: Instant,
    evidence: Mutex<Evidence>,
}

impl Book {
    pub fn new(schedule: &str) -> Self {
        Self {
            start: Instant::now(),
            evidence: Mutex::new(Evidence {
                schedule: schedule.to_owned(),
                base_ms: unix_ms(),
                ..Evidence::default()
            }),
        }
    }

    pub fn now(&self) -> Micros {
        u64::try_from(self.start.elapsed().as_micros()).unwrap_or(u64::MAX)
    }

    /// Runs `change` on the evidence. Keep it short: every part waits for it.
    pub fn with<R>(&self, change: impl FnOnce(&mut Evidence) -> R) -> R {
        let mut evidence = self.evidence.lock().unwrap_or_else(PoisonError::into_inner);
        change(&mut evidence)
    }

    pub fn find(&self, finding: Finding) {
        self.with(|evidence| evidence.findings.push(finding));
    }

    pub fn take(&self) -> Evidence {
        self.with(std::mem::take)
    }
}

pub fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| u64::try_from(elapsed.as_millis()).ok())
        .unwrap_or_default()
}
