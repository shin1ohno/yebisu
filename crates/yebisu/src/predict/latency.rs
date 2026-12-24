//! How long the app itself takes to show a key. Durations only: which key it
//! was is never kept.
use std::time::Duration;

/// Buckets of `STEP`, up to 100 ms; the last holds everything longer.
const BUCKETS: usize = 401;
const STEP: Duration = Duration::from_micros(250);

#[derive(Clone, Debug)]
pub(crate) struct Latency {
    counts: [u64; BUCKETS],
    count: u64,
    max: Duration,
}

impl Default for Latency {
    fn default() -> Self {
        Self {
            counts: [0; BUCKETS],
            count: 0,
            max: Duration::ZERO,
        }
    }
}

impl Latency {
    pub(crate) fn record(&mut self, took: Duration) {
        let bucket = usize::try_from(took.as_micros() / STEP.as_micros())
            .unwrap_or(usize::MAX)
            .min(BUCKETS - 1);
        if let Some(count) = self.counts.get_mut(bucket) {
            *count = count.saturating_add(1);
        }
        self.count = self.count.saturating_add(1);
        self.max = self.max.max(took);
    }

    pub(crate) fn count(&self) -> u64 {
        self.count
    }

    pub(crate) fn max(&self) -> Duration {
        self.max
    }

    /// The time `percent` of the keys did not exceed, rounded up to a
    /// bucket's end and never above the longest. `None` without a key.
    pub(crate) fn percentile(&self, percent: u64) -> Option<Duration> {
        let bucket = rank(&self.counts, percent)?;
        if bucket + 1 == BUCKETS {
            return Some(self.max);
        }
        let end = STEP.saturating_mul(u32::try_from(bucket + 1).unwrap_or(u32::MAX));
        Some(end.min(self.max))
    }
}

/// The bucket that holds the key at `percent` of all counted ones.
pub(super) fn rank(counts: &[u64], percent: u64) -> Option<usize> {
    let count = counts.iter().sum::<u64>();
    let wanted = count.saturating_mul(percent).div_ceil(100).max(1);
    let mut seen = 0;
    counts.iter().position(|bucket| {
        seen += bucket;
        seen >= wanted
    })
}

#[cfg(test)]
#[path = "latency_tests.rs"]
mod tests;
