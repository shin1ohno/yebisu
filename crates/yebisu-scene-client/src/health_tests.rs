use std::time::{Duration, Instant};

use super::{Beat, Health, MAX_WAITING};
use crate::Timing;

const SECOND: Duration = Duration::from_secs(1);

/// The clock of the contract: ping every 5 s, dead after 15 s.
fn health(start: Instant) -> Health {
    Health::new(Timing::default(), start)
}

/// Ticks when it asks to be ticked, until `end`; what it wanted, and when in
/// tenths of a second.
fn run(health: &mut Health, start: Instant, end: Duration) -> Vec<(u128, Beat)> {
    let mut beats = Vec::new();
    let mut now = start;
    while now <= start + end {
        let beat = health.tick(now);
        if beat != Beat::Rest {
            beats.push(((now - start).as_millis() / 100, beat));
        }
        if beat == Beat::Dead {
            break;
        }
        now = health.due().max(now + Duration::from_millis(1));
    }
    beats
}

#[test]
fn a_silent_host_is_asked_and_then_given_up() {
    let start = Instant::now();
    let beats = run(&mut health(start), start, SECOND * 60);
    let expected = [
        (0, Beat::Ping(1)),
        (50, Beat::Ping(2)),
        (100, Beat::Ping(3)),
        (150, Beat::Dead),
    ];
    assert_eq!(beats, expected);
}

#[test]
fn a_host_that_answers_lives() {
    let start = Instant::now();
    let mut health = health(start);
    for n in 1..=100 {
        let asked = start + SECOND * 5 * (n - 1);
        assert_eq!(health.tick(asked), Beat::Ping(n));
        let answered = asked + Duration::from_millis(80);
        health.heard(answered);
        assert_eq!(health.pong(n, answered), Some(Duration::from_millis(80)));
        assert_eq!(health.stalled(answered + SECOND * 4), None);
    }
}

#[test]
fn bytes_without_an_answer_keep_it_alive_but_stalled() {
    let start = Instant::now();
    let mut health = health(start);
    let mut pings = 0;
    // A picture that takes two minutes. The host hangs up on a client that says
    // nothing for 15 s, so the questions go on.
    for second in 0..120 {
        let now = start + SECOND * second;
        health.heard(now);
        match health.tick(now) {
            Beat::Dead => panic!("a picture is still arriving"),
            Beat::Ping(_) => pings += 1,
            Beat::Rest => {}
        }
        let overdue = second >= 3;
        assert_eq!(health.stalled(now), overdue.then_some(start), "{second}");
    }
    assert_eq!(pings, 120 / 5);
    assert!(health.waiting.len() <= MAX_WAITING);
    // One answer covers all of them.
    let took = health.pong(pings, start + SECOND * 120);
    assert_eq!(took, Some(SECOND * 5), "the last one is remembered");
    assert_eq!(health.stalled(start + SECOND * 120), None);
}

#[test]
fn answers_nobody_waits_for_are_ignored() {
    let start = Instant::now();
    let mut health = health(start);
    assert_eq!(health.pong(9, start), None);
    assert_eq!(health.tick(start), Beat::Ping(1));
    assert_eq!(health.pong(0, start), None);
    assert!(health.stalled(start + SECOND * 3).is_some());
    assert_eq!(health.pong(1, start + SECOND), Some(SECOND));
    assert_eq!(health.pong(1, start + SECOND), None);
}

#[test]
fn time_that_this_process_slept_is_not_the_hosts_fault() {
    let start = Instant::now();
    let mut health = health(start);
    assert_eq!(health.tick(start), Beat::Ping(1));
    let woken = start + SECOND * 3600;
    assert_eq!(health.tick(woken), Beat::Ping(2));
    // From here it has the full time again.
    assert_eq!(health.tick(woken + SECOND * 9), Beat::Ping(3));
    assert_eq!(health.tick(woken + SECOND * 14), Beat::Ping(4));
    assert_eq!(health.tick(woken + SECOND * 15), Beat::Dead);
}
