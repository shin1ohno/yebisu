use super::*;

const HOUR: u64 = 3_600_000;
const YEAR: u64 = 365 * DAY;
const T: u64 = 1_800_000_000_000;

fn line(at: u64, fact: Fact) -> Line {
    Line {
        at: Moment(at),
        fact,
    }
}

fn started(at: u64) -> Line {
    let version = String::new();
    line(at, Fact::Started { version })
}

fn alive(at: u64) -> Line {
    let whole = Moment(at);
    line(at, Fact::Alive { whole })
}

/// A belief at the start of a run at `wall`, by a steady clock that shows 0.
fn begun(lines: &[Line], wall: u64) -> Belief {
    let mut belief = Belief::recall(lines, None);
    belief.start(Moment(wall), Moment(0));
    belief
}

#[test]
fn an_ordinary_clock_is_believed() {
    let mut belief = begun(&[], T);
    assert!(belief.is_firm());
    for hour in 1..100 {
        let (wall, steady) = (T + hour * HOUR, hour * HOUR);
        assert_eq!(belief.look(Moment(wall), Moment(steady)), None);
    }
    // Set back by hours, and forth again.
    for wall in [T + 91 * HOUR, T + 100 * HOUR] {
        assert_eq!(belief.look(Moment(wall), Moment(100 * HOUR)), None);
        assert!(belief.is_firm());
    }
}

#[test]
fn a_clock_that_jumps_ahead_has_to_hold_for_a_day() {
    let mut belief = begun(&[], T);
    let expected = Moment(T + HOUR);
    let doubted = belief.look(Moment(T + YEAR), Moment(HOUR));
    assert_eq!(doubted, Some(Fact::ClockDoubted { expected }));
    assert!(!belief.is_firm());
    // It is set right.
    let mut right = belief;
    let trusted = right.look(Moment(T + 2 * HOUR), Moment(2 * HOUR));
    assert_eq!(trusted, Some(Fact::ClockTrusted));
    assert!(right.is_firm());
    // Or it goes on like that.
    for hour in 2..25 {
        let (wall, steady) = (T + YEAR + (hour - 1) * HOUR, hour * HOUR);
        assert_eq!(belief.look(Moment(wall), Moment(steady)), None, "{hour}");
        assert!(!belief.is_firm());
    }
    let (wall, steady) = (T + YEAR + 24 * HOUR, 25 * HOUR);
    let trusted = belief.look(Moment(wall), Moment(steady));
    assert_eq!(trusted, Some(Fact::ClockTrusted));
    assert!(belief.is_firm());
}

#[test]
fn a_second_jump_starts_the_day_anew() {
    let mut belief = begun(&[], T);
    belief.look(Moment(T + YEAR), Moment(HOUR));
    belief.look(Moment(T + YEAR + 20 * HOUR), Moment(21 * HOUR));
    let jumped = belief.look(Moment(T + 3 * YEAR), Moment(22 * HOUR));
    assert!(matches!(jumped, Some(Fact::ClockDoubted { .. })));
    belief.look(Moment(T + 3 * YEAR + 10 * HOUR), Moment(32 * HOUR));
    assert!(!belief.is_firm());
}

/// The clock of a host without a battery is wrong at every start.
#[test]
fn doubt_outlives_a_restart() {
    let far = T + YEAR;
    let mut lines = vec![started(T), alive(T + HOUR)];
    assert!(!begun(&lines, far).is_firm());
    lines.extend([started(far), alive(far + HOUR)]);
    assert!(!begun(&lines, far + 2 * HOUR).is_firm());
    assert!(begun(&lines, T + 2 * HOUR).is_firm());
    // Time in which no recorder ran does not count.
    assert!(!begun(&lines, far + 90 * HOUR).is_firm());
    // A day of runs together does.
    lines.extend([started(far + 90 * HOUR), alive(far + 112 * HOUR)]);
    let mut belief = begun(&lines, far + 120 * HOUR);
    assert!(!belief.is_firm());
    let wall = Moment(far + 122 * HOUR);
    assert_eq!(
        belief.look(wall, Moment(2 * HOUR)),
        Some(Fact::ClockTrusted)
    );
}

#[test]
fn a_jump_within_a_run_is_remembered() {
    let far = T + YEAR;
    let expected = Moment(T + HOUR);
    let lines = [
        started(T),
        line(far, Fact::ClockDoubted { expected }),
        alive(far),
        alive(far + HOUR),
    ];
    assert!(!begun(&lines, far + 2 * HOUR).is_firm());
    let trusted = [&lines[..], &[line(far + HOUR, Fact::ClockTrusted)]].concat();
    assert!(begun(&trusted, far + 2 * HOUR).is_firm());
}

#[test]
fn without_a_journal_the_recordings_say_how_late_it_is() {
    let mut belief = Belief::recall(&[], Some(Moment(T)));
    assert!(matches!(
        belief.start(Moment(T + YEAR), Moment(0)),
        Some(Fact::ClockDoubted { .. })
    ));
}
