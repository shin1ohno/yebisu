//! The liveness clock: a probe after an interval of silence, a loss after a
//! second one, and no extension from this side's own sends
//! (ET:src/terminal/TerminalClient.cpp:687-702, ET master 1e7a769).

use std::time::{Duration, Instant};

use yebisu_et::keepalive::{Due, KEEP_ALIVE_INTERVAL, KeepAlive};

fn after(start: Instant, millis: u64) -> Instant {
    start + Duration::from_millis(millis)
}

#[test]
fn the_interval_is_ets() {
    assert_eq!(KEEP_ALIVE_INTERVAL, Duration::from_secs(5));
}

#[test]
fn an_unanswered_probe_is_missed() {
    let start = Instant::now();
    let mut clock = KeepAlive::new(KEEP_ALIVE_INTERVAL);
    clock.start(start);
    assert_eq!(clock.poll(after(start, 4_999)), Due::Wait);
    assert_eq!(clock.poll(after(start, 5_000)), Due::Send);
    assert!(clock.waiting());
    assert_eq!(clock.poll(after(start, 9_999)), Due::Wait);
    assert_eq!(clock.poll(after(start, 10_000)), Due::Missed);
}

#[test]
fn a_reply_clears_the_probe() {
    let start = Instant::now();
    let mut clock = KeepAlive::new(KEEP_ALIVE_INTERVAL);
    clock.start(start);
    assert_eq!(clock.poll(after(start, 5_000)), Due::Send);
    clock.received(after(start, 6_000));
    assert!(!clock.waiting());
    assert_eq!(clock.poll(after(start, 10_999)), Due::Wait);
    assert_eq!(clock.poll(after(start, 11_000)), Due::Send);
}

/// Only received packets move the clock: polling, which is all this side's
/// own sends amount to, never postpones a loss.
#[test]
fn sending_never_extends_the_clock() {
    let start = Instant::now();
    let mut clock = KeepAlive::new(KEEP_ALIVE_INTERVAL);
    clock.start(start);
    for millis in (0..5_000).step_by(100) {
        assert_eq!(clock.poll(after(start, millis)), Due::Wait);
    }
    assert_eq!(clock.poll(after(start, 5_000)), Due::Send);
    for millis in (5_100..10_000).step_by(100) {
        assert_eq!(clock.poll(after(start, millis)), Due::Wait);
    }
    assert_eq!(clock.poll(after(start, 10_000)), Due::Missed);
}

/// A probe sent by `check_now()` is awaited at the clock's next deadline.
#[test]
fn an_extra_probe_is_awaited() {
    let start = Instant::now();
    let mut clock = KeepAlive::new(KEEP_ALIVE_INTERVAL);
    clock.start(start);
    clock.probed(after(start, 1_000), Duration::from_secs(3));
    assert!(clock.waiting());
    assert_eq!(clock.poll(after(start, 3_999)), Due::Wait);
    assert_eq!(clock.poll(after(start, 4_000)), Due::Missed);
}

/// A probe sent just before the clock's deadline still waits its own time
/// (review 7d32a9f0, item 2).
#[test]
fn a_probe_near_the_deadline_gets_its_full_wait() {
    let start = Instant::now();
    let mut clock = KeepAlive::new(KEEP_ALIVE_INTERVAL);
    clock.start(start);
    clock.probed(after(start, 4_950), Duration::from_secs(3));
    assert_eq!(clock.poll(after(start, 5_000)), Due::Send);
    assert_eq!(clock.poll(after(start, 7_949)), Due::Wait);
    clock.received(after(start, 5_030));
    assert!(!clock.waiting());
    assert_eq!(clock.poll(after(start, 7_950)), Due::Wait);
}

/// Whoever sleeps until the clock's next deadline must not sleep past the
/// probe's.
#[test]
fn the_next_deadline_is_the_probes_when_it_comes_first() {
    let start = Instant::now();
    let mut clock = KeepAlive::new(KEEP_ALIVE_INTERVAL);
    clock.start(start);
    assert_eq!(clock.deadline(), Some(after(start, 5_000)));
    clock.probed(after(start, 1_000), Duration::from_secs(3));
    assert_eq!(clock.deadline(), Some(after(start, 4_000)));
    clock.received(after(start, 1_050));
    assert_eq!(clock.deadline(), Some(after(start, 6_050)));
    clock.probed(after(start, 5_000), Duration::from_secs(3));
    assert_eq!(clock.deadline(), Some(after(start, 6_050)));
}

#[test]
fn a_stopped_clock_never_fires() {
    let start = Instant::now();
    let mut clock = KeepAlive::new(KEEP_ALIVE_INTERVAL);
    clock.received(start);
    clock.probed(start, Duration::from_secs(3));
    assert!(!clock.running());
    assert_eq!(clock.poll(after(start, 600_000)), Due::Wait);
    clock.start(start);
    clock.stop();
    assert_eq!(clock.poll(after(start, 600_000)), Due::Wait);
    assert_eq!(clock.deadline(), None);
}

/// After a 600 s freeze the first look sends a probe rather than declaring a
/// loss, unless a probe was already waiting.
#[test]
fn a_long_freeze_probes_first() {
    let start = Instant::now();
    let mut clock = KeepAlive::new(KEEP_ALIVE_INTERVAL);
    clock.start(start);
    assert_eq!(clock.poll(after(start, 600_000)), Due::Send);
    assert_eq!(clock.poll(after(start, 604_999)), Due::Wait);
    assert_eq!(clock.poll(after(start, 605_000)), Due::Missed);
}
