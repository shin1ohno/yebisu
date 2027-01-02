//! The deck's clock in host tests: it stands still, per test thread, until the
//! test moves it on. GPUI's tests run the deck on the test's own thread.
use std::{
    cell::Cell,
    time::{Duration, Instant},
};

thread_local! {
    static NOW: Cell<Instant> = Cell::new(Instant::now());
}

pub(crate) fn now() -> Instant {
    NOW.with(Cell::get)
}

/// Moves this thread's clock on by `by`.
pub(crate) fn pass(by: Duration) {
    NOW.with(|now| now.set(now.get() + by));
}
