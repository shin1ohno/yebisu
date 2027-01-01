use super::*;
use std::time::Duration;

const HOUR: u64 = 60 * 60 * 1000;

#[test]
fn time_goes_on_when_the_clock_was_ahead() {
    let (mut pace, start) = (Pace::default(), Instant::now());
    let after = |ms| start + Duration::from_millis(ms);
    assert_eq!(pace.at(Moment(2 * HOUR), start), Moment(2 * HOUR));
    // An hour back, and ten seconds later.
    assert_eq!(pace.at(Moment(HOUR), after(0)), Moment(2 * HOUR));
    assert_eq!(pace.held(), Moment(2 * HOUR));
    let mut last = Moment(0);
    for passed in (0..3 * HOUR).step_by(1_000) {
        let wall = Moment(HOUR + passed);
        let at = pace.at(wall, after(passed));
        assert!(at >= last && at >= wall, "{at:?} after {last:?}");
        let half = wall.max(Moment(2 * HOUR + passed / 2));
        assert!(half.since(at) <= 500, "{at:?}, not {half:?}");
        last = at;
    }
    assert!(pace.held() <= Moment(3 * HOUR), "they met");
}

#[test]
fn an_earlier_run_was_ahead() {
    let (mut pace, start) = (Pace::default(), Instant::now());
    pace.go_on_from(Moment(400), Moment(500), start);
    assert_eq!(pace.at(Moment(500), start), Moment(500));
    pace.go_on_from(Moment(900), Moment(500), start);
    let later = start + Duration::from_millis(100);
    assert_eq!(pace.at(Moment(600), later), Moment(950));
    // A clock that was wrong by a year is not followed.
    pace.go_on_from(Moment(9_000 * HOUR), Moment(700), later);
    assert_eq!(pace.at(Moment(2_000), later), Moment(2_000));
}

#[test]
fn two_threads_may_ask_in_the_wrong_order() {
    let (mut pace, start) = (Pace::default(), Instant::now());
    pace.at(Moment(100), start);
    assert_eq!(pace.at(Moment(99), start), Moment(100));
    assert_eq!(pace.held(), Moment(0));
}
