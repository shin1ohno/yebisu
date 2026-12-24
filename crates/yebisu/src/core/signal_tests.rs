//! The signal wakes its thread once per raise and never loses one.
use super::Signal;
use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

fn far() -> Instant {
    Instant::now() + Duration::from_secs(60)
}

#[test]
fn a_raise_before_the_wait_is_kept_and_taken_once() {
    let signal = Signal::default();
    signal.raise();
    signal.raise();
    assert!(signal.wait_until(far()), "raised before the wait");
    let started = Instant::now();
    assert!(!signal.wait_until(started + Duration::from_millis(20)));
    assert!(started.elapsed() >= Duration::from_millis(20));
}

#[test]
fn a_passed_deadline_still_takes_a_raise() {
    let signal = Signal::default();
    signal.raise();
    assert!(signal.wait_until(Instant::now()));
    assert!(!signal.wait_until(Instant::now()));
}

/// Four threads fill a counter and raise; the waiter, whose own deadline is a
/// minute away, sees every value.
#[test]
fn nothing_added_before_a_raise_is_missed() {
    const EACH: u64 = 20_000;
    let (signal, added) = (Signal::default(), Arc::new(AtomicU64::new(0)));
    let threads = (0..4)
        .map(|_| {
            let (signal, added) = (signal.clone(), added.clone());
            std::thread::spawn(move || {
                for _ in 0..EACH {
                    added.fetch_add(1, Ordering::Release);
                    signal.raise();
                }
            })
        })
        .collect::<Vec<_>>();
    let started = Instant::now();
    while added.load(Ordering::Acquire) < 4 * EACH {
        assert!(signal.wait_until(far()), "a lost raise");
    }
    assert!(started.elapsed() < Duration::from_secs(30));
    for thread in threads {
        assert!(thread.join().is_ok());
    }
}
