//! Counts only: never a key, a character or a piece of the screen.

use std::time::Duration;

/// Upper bounds of the confirm-time buckets, in milliseconds; the last
/// bucket holds everything longer.
pub const BUCKETS_MS: [u64; 9] = [10, 25, 50, 100, 200, 400, 800, 1600, 3200];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counters {
    // keep-sorted start
    /// Guesses the server's screen confirmed.
    pub confirmed: u64,
    /// Keys whose result was drawn before the server's answer.
    pub drawn: u64,
    /// Keys given to the engine.
    pub keys: u64,
    /// Guesses the server's screen proved wrong after they were drawn.
    pub repaired: u64,
    /// Keys that could not be guessed (completion, history, submit, ...).
    pub silent: u64,
    /// Keys held back because no echo was proven (password prompts, a new
    /// prompt, a program not seen echoing yet).
    pub withheld: u64,
    // keep-sorted end
    /// Time from a key to the frame that confirmed it, by `BUCKETS_MS`.
    pub confirm_ms: [u64; BUCKETS_MS.len() + 1],
}

impl Counters {
    pub(crate) fn confirm(&mut self, after: Duration) {
        self.confirmed = self.confirmed.saturating_add(1);
        let after = u64::try_from(after.as_millis()).unwrap_or(u64::MAX);
        let bucket = BUCKETS_MS
            .iter()
            .position(|&bound| after <= bound)
            .unwrap_or(BUCKETS_MS.len());
        if let Some(count) = self.confirm_ms.get_mut(bucket) {
            *count = count.saturating_add(1);
        }
    }
}
