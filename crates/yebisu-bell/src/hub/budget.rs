//! How much a linked host may cause. Every question of it wakes devices and
//! makes lines in this host's record, so a host that was taken over, or one
//! that repeats itself, could otherwise fill the disk and silence all others.

const HOUR_MS: u64 = 60 * 60 * 1_000;

/// So many at once, and so many more every hour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Allowance {
    pub(crate) at_once: u64,
    pub(crate) per_hour: u64,
}

/// Questions the devices hear of. Twenty agents at work ask a few hundred an
/// hour, and somebody has to answer them.
pub(super) const QUESTIONS: Allowance = Allowance {
    at_once: 1_024,
    per_hour: 600,
};
/// Questions that are only written down: a host that comes back after days
/// brings what happened there meanwhile.
pub(crate) const WRITTEN: Allowance = Allowance {
    at_once: 4_096,
    per_hour: 600,
};
/// Lines about the link itself, on a network that comes and goes.
pub(super) const LINK_LINES: Allowance = Allowance {
    at_once: 240,
    per_hour: 120,
};

/// What is left of an [`Allowance`].
#[derive(Clone, Copy, Debug)]
pub(crate) struct Budget {
    allowance: Allowance,
    /// In parts of one: as many as an hour has milliseconds.
    left: u64,
    at_ms: u64,
}

impl Budget {
    pub(crate) fn new(allowance: Allowance, now_ms: u64) -> Self {
        Self {
            allowance,
            left: allowance.at_once * HOUR_MS,
            at_ms: now_ms,
        }
    }

    /// Takes `count` of it, or nothing when there is not enough.
    pub(crate) fn take(&mut self, count: usize, now_ms: u64) -> bool {
        let passed = now_ms.saturating_sub(self.at_ms).min(HOUR_MS * 24);
        let more = passed.saturating_mul(self.allowance.per_hour);
        let most = self.allowance.at_once * HOUR_MS;
        self.left = self.left.saturating_add(more).min(most);
        self.at_ms = now_ms;
        let cost = u64::try_from(count)
            .unwrap_or(u64::MAX)
            .saturating_mul(HOUR_MS);
        match self.left.checked_sub(cost) {
            Some(left) => {
                self.left = left;
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
#[path = "budget_tests.rs"]
mod tests;
