use super::*;

#[test]
fn clocks_that_disagree_do_not_matter() {
    for (theirs, ours) in [(0, 5_000_000), (5_000_000, 0), (7, 7)] {
        let mut transit = Transit::default();
        for step in 0..500 {
            let (sent, now) = (theirs + step * 1_000, ours + step * 1_000 + step % 40);
            transit.check(sent, now).unwrap();
        }
        // One that was on its way for five seconds is fine, for seven is not.
        let (sent, now) = (theirs + 600_000, ours + 600_000);
        transit.check(sent, now + 5_000).unwrap();
        assert!(transit.check(sent, now + 7_000).is_err());
    }
}

/// A host that slept gets everything at once when it wakes up.
#[test]
fn what_waited_through_a_sleep_is_too_old() {
    let mut transit = Transit::default();
    transit.check(1_000, 1_000).unwrap();
    assert!(transit.check(5_000, 305_000).is_err());
}

/// Two clocks that drift apart by a second in an hour, for a week.
#[test]
fn a_drift_adds_up_to_nothing() {
    let mut transit = Transit::default();
    for step in 0..151_200_u64 {
        let sent = step * 4_000;
        transit.check(sent, sent + sent / 3_600).unwrap();
        transit.check(sent, sent + sent / 3_600 + 5_000).unwrap();
    }
}
