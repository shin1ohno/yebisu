use super::*;
use std::{
    sync::{MutexGuard, OnceLock},
    time::Duration,
};

/// The queue is one per process: tests that record take turns.
pub(crate) fn turn() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    TURN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// When the record's clock stopped, and how far it was moved on since.
static STOPPED: OnceLock<Instant> = OnceLock::new();
static SKIPPED: AtomicU64 = AtomicU64::new(0);
/// Since when the stopped clock goes with time itself ([`run`]).
static RUNS: Mutex<Option<Instant>> = Mutex::new(None);

pub(crate) fn clock() -> Instant {
    let runs = RUNS.lock().unwrap_or_else(PoisonError::into_inner);
    let from = STOPPED.get().copied().unwrap_or_else(Instant::now);
    let gone = runs.map_or(Duration::ZERO, |since| since.elapsed());
    from + Duration::from_micros(SKIPPED.load(Ordering::Acquire)) + gone
}

/// The stopped clock goes with time itself until [`stand`]: nobody moves a hand,
/// and how long the app takes is what the record is about.
pub(crate) fn run() {
    let mut runs = RUNS.lock().unwrap_or_else(PoisonError::into_inner);
    runs.get_or_insert_with(Instant::now);
}

pub(crate) fn stand() {
    let mut runs = RUNS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(since) = runs.take() {
        skip(since.elapsed());
    }
}

/// From now on only [`skip`] moves the record's clock, so how long a busy machine
/// takes is in no record. For the whole process: only a test that has the
/// process for itself may call it (`hand_tests`).
pub(crate) fn stop() {
    STOPPED.get_or_init(Instant::now);
}

/// Moves the stopped clock on.
pub(crate) fn skip(by: Duration) {
    assert!(STOPPED.get().is_some(), "the clock runs by itself");
    let by = u64::try_from(by.as_micros()).unwrap_or(u64::MAX);
    SKIPPED.fetch_add(by, Ordering::AcqRel);
}

fn launch(pid: u32) -> Event {
    Event::Launch { pid }
}

#[test]
fn records_only_while_a_tape_runs_and_in_order() {
    let _turn = turn();
    record(|| panic!("no session runs, so no event may be built"));
    let tape = Tape::start();
    record(|| launch(1));
    record(|| launch(2));
    let events: Vec<Event> = tape.take().into_iter().map(|(_, event)| event).collect();
    assert_eq!(events, [launch(1), launch(2)]);
    drop(tape);
    record(|| panic!("the session ended"));
}

#[test]
fn a_full_queue_reports_what_it_lost() {
    let _turn = turn();
    let tape = Tape::start();
    for pid in 0..(QUEUE as u32 + 3) {
        record(|| launch(pid));
    }
    let events = tape.take();
    assert_eq!(events.len(), QUEUE + 1);
    assert_eq!(
        events.last().map(|(_, event)| event),
        Some(&Event::Lost { count: 3 })
    );
    assert!(tape.take().is_empty());
}

#[test]
fn a_new_tape_takes_over_and_the_old_ones_end_does_not_stop_it() {
    let _turn = turn();
    let old = Tape::start();
    let new = Tape::start();
    drop(old);
    record(|| launch(7));
    assert_eq!(new.take().len(), 1);
}

/// Tests share the process, so each of them has an app on its own thread.
#[test]
fn the_app_of_another_test_does_not_tap_into_the_tape() {
    let _turn = turn();
    let tape = Tape::start();
    let other = std::thread::spawn(|| check_tap!(launch(9)));
    assert!(other.join().is_ok());
    check_tap!(launch(1));
    let events: Vec<Event> = tape.take().into_iter().map(|(_, event)| event).collect();
    assert_eq!(events, [launch(1)]);
}
