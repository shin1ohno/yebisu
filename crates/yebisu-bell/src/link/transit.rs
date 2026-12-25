//! How long a message was on its way. The two hosts' clocks have nothing to do
//! with each other, so the quickest message of late says how far they are apart,
//! and whatever another one took longer is its delay.
//!
//! It matters when a network or a whole host stood still in between: what the
//! kernel delivers then is an answer from minutes ago, to somebody who has long
//! been told that it failed.

use super::{Error, Result, STALE};
use std::collections::VecDeque;

/// Messages looked back at. Some of them are never slow, and they span a time in
/// which no two clocks drift apart by much.
const LOOK_BACK: usize = 32;

#[derive(Debug, Default)]
pub(super) struct Transit(VecDeque<i64>);

impl Transit {
    /// Takes a message in that was sent at `sent_ms` on the other host's clock
    /// and came at `now_ms` on this one's. An error when it was on its way for
    /// too long.
    pub(super) fn check(&mut self, sent_ms: u64, now_ms: u64) -> Result<()> {
        let apart = signed(now_ms).saturating_sub(signed(sent_ms));
        let quickest = self.0.iter().min().copied().unwrap_or(apart);
        let stale = i64::try_from(STALE.as_millis()).unwrap_or(i64::MAX);
        if apart.saturating_sub(quickest) > stale {
            return Err(Error::Gone);
        }
        self.0.push_back(apart);
        if self.0.len() > LOOK_BACK {
            self.0.pop_front();
        }
        Ok(())
    }
}

fn signed(ms: u64) -> i64 {
    i64::try_from(ms).unwrap_or(i64::MAX)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
