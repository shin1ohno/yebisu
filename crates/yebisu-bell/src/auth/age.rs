//! Time for lifetimes: how long this program has been running, its sleep included.

use crate::clock::Clock;

/// How far the wall clock must run ahead of the monotonic one to count as sleep.
/// Less is rounding, or NTP at work.
const SLEEP_MS: u64 = 1_000;

/// The monotonic clock stands still while a host sleeps, and only the wall clock
/// shows that a night went by. That one can also be set back, which must not make
/// a right last longer. So time never goes back here, and a jump of the wall
/// clock ahead can only end something too early.
#[derive(Debug)]
pub(crate) struct Age {
    mono_ms: u64,
    wall_ms: u64,
    age_ms: u64,
}

impl Age {
    pub(crate) fn new(clock: &dyn Clock) -> Self {
        Self {
            mono_ms: clock.mono_ms(),
            wall_ms: clock.wall_ms(),
            age_ms: 0,
        }
    }

    pub(crate) fn now(&mut self, clock: &dyn Clock) -> u64 {
        let (mono_ms, wall_ms) = (clock.mono_ms(), clock.wall_ms());
        let awake = mono_ms.saturating_sub(self.mono_ms);
        let ahead = wall_ms.saturating_sub(self.wall_ms).saturating_sub(awake);
        let asleep = if ahead > SLEEP_MS { ahead } else { 0 };
        (self.mono_ms, self.wall_ms) = (mono_ms, wall_ms);
        self.age_ms = self.age_ms.saturating_add(awake).saturating_add(asleep);
        self.age_ms
    }
}
