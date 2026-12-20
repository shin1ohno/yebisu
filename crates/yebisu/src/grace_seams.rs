//! Host-test seams for the grace (`grace.rs`, `reconnect.rs`): a system
//! clock the test moves on, and background time it grants, both per test
//! thread. GPUI's test timers run on the test's own thread.
use super::Task;
use std::{
    cell::Cell,
    time::{Duration, SystemTime},
};

thread_local! {
    static SHIFT: Cell<Duration> = const { Cell::new(Duration::ZERO) };
    static BEGUN: Cell<u32> = const { Cell::new(0) };
    static HELD: Cell<u32> = const { Cell::new(0) };
}

/// The system clock, moved on by every `pass` on this thread.
pub(crate) fn now() -> SystemTime {
    SystemTime::now() + SHIFT.with(Cell::get)
}

/// Moves this thread's clock on by `by`, as a suspension or a sleep would.
pub(crate) fn pass(by: Duration) {
    SHIFT.with(|shift| shift.set(shift.get() + by));
}

/// Background time the system grants, counted while it is held.
pub(crate) fn granted() -> Option<Task> {
    BEGUN.with(|begun| begun.set(begun.get() + 1));
    HELD.with(|held| held.set(held.get() + 1));
    Some(Box::new(Granted))
}

/// Background time the system refuses.
pub(crate) fn refused() -> Option<Task> {
    BEGUN.with(|begun| begun.set(begun.get() + 1));
    None
}

struct Granted;

impl Drop for Granted {
    fn drop(&mut self) {
        HELD.with(|held| held.set(held.get().saturating_sub(1)));
    }
}

/// Background time asked for on this thread.
pub(crate) fn begun() -> u32 {
    BEGUN.with(Cell::get)
}

/// Granted background time not given back yet on this thread.
pub(crate) fn held() -> u32 {
    HELD.with(Cell::get)
}
