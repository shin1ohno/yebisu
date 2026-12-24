//! What Settings > About tells about predicted echo: counts and times since
//! the app started or the last Reset, as text the owner can copy.
use super::latency::{Latency, rank};
use crate::i18n::typing as words;
use std::time::Duration;
use yebisu_predict::{BUCKETS_MS, Counters};

/// Counts of one view's engine or, summed, of the whole app.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Tally {
    // keep-sorted start
    pub(super) confirm_ms: [u64; BUCKETS_MS.len() + 1],
    pub(super) confirmed: u64,
    pub(super) corrected: u64,
    pub(super) held_back: u64,
    pub(super) keys: u64,
    pub(super) shown: u64,
    pub(super) unguessed: u64,
    // keep-sorted end
}

impl Tally {
    /// `barriers` were given to the engine as keys nobody typed; `unfollowed`
    /// keys were typed where the engine was not given them.
    pub(super) fn new(counters: Counters, barriers: u64, unfollowed: u64) -> Self {
        let typed = |count: u64| count.saturating_sub(barriers).saturating_add(unfollowed);
        Self {
            confirm_ms: counters.confirm_ms,
            confirmed: counters.confirmed,
            corrected: counters.repaired,
            held_back: counters.withheld,
            keys: typed(counters.keys),
            shown: counters.drawn,
            unguessed: typed(counters.silent),
        }
    }

    fn combined(&self, other: &Self, with: fn(u64, u64) -> u64) -> Self {
        let mut confirm_ms = self.confirm_ms;
        for (count, other) in confirm_ms.iter_mut().zip(other.confirm_ms) {
            *count = with(*count, other);
        }
        Self {
            confirm_ms,
            confirmed: with(self.confirmed, other.confirmed),
            corrected: with(self.corrected, other.corrected),
            held_back: with(self.held_back, other.held_back),
            keys: with(self.keys, other.keys),
            shown: with(self.shown, other.shown),
            unguessed: with(self.unguessed, other.unguessed),
        }
    }

    pub(super) fn since(&self, earlier: &Self) -> Self {
        self.combined(earlier, u64::saturating_sub)
    }

    pub(super) fn add(&mut self, new: &Self) {
        *self = self.combined(new, u64::saturating_add);
    }
}

/// Everything the report is made of.
#[derive(Clone, Debug, Default)]
pub(super) struct Report {
    pub(super) tally: Tally,
    /// From the input callback until the guess was ready to be drawn.
    pub(super) ready: Latency,
    /// From the input callback to the end of the paint that had it first.
    pub(super) painted: Latency,
}

impl Report {
    /// One line per fact. `reset`: counted since Reset, not since the start.
    pub(super) fn text(&self, on: bool, reset: bool, counted: Duration) -> String {
        let tally = &self.tally;
        let mut lines = vec![words::with(
            if reset {
                "typing-report-since-reset"
            } else {
                "typing-report-since-start"
            },
            &[("minutes", (counted.as_secs() / 60).into())],
        )];
        if !on {
            lines.push(words::text("typing-report-off"));
        }
        for (id, count) in [
            ("typing-report-keys", tally.keys),
            ("typing-report-shown", tally.shown),
            ("typing-report-confirmed", tally.confirmed),
            ("typing-report-corrected", tally.corrected),
            ("typing-report-held-back", tally.held_back),
            ("typing-report-unguessed", tally.unguessed),
        ] {
            lines.push(words::with(id, &[("count", count.into())]));
        }
        lines.push(words::with(
            "typing-report-confirm-time",
            &[
                ("p50", bound(&tally.confirm_ms, 50).into()),
                ("p95", bound(&tally.confirm_ms, 95).into()),
            ],
        ));
        for (id, latency) in [
            ("typing-report-ready", &self.ready),
            ("typing-report-painted", &self.painted),
        ] {
            let at = |percent| milliseconds(latency.percentile(percent));
            let max = milliseconds((latency.count() > 0).then(|| latency.max()));
            lines.push(words::with(
                id,
                &[
                    ("p50", at(50).into()),
                    ("p95", at(95).into()),
                    ("max", max.into()),
                ],
            ));
        }
        lines.push(words::text("typing-report-glass"));
        lines.join("\n")
    }
}

const NONE: &str = "–";

fn milliseconds(time: Option<Duration>) -> String {
    time.map_or_else(
        || NONE.to_owned(),
        |time| format!("{:.1} ms", time.as_secs_f64() * 1000.),
    )
}

/// The engine counts these times in wide buckets: the bucket's upper end.
fn bound(counts: &[u64], percent: u64) -> String {
    let Some(bucket) = rank(counts, percent) else {
        return NONE.to_owned();
    };
    match BUCKETS_MS.get(bucket) {
        Some(end) => format!("≤ {end} ms"),
        None => format!("> {} ms", BUCKETS_MS.last().copied().unwrap_or_default()),
    }
}

#[cfg(test)]
#[path = "report_tests.rs"]
mod tests;
