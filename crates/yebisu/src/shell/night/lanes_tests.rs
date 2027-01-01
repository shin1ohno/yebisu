use super::*;
use crate::shell::night::fake::{self, FROM, NOW, ZONE};

fn written(track: Track, zone: Zone, width: f32) -> Vec<String> {
    hours(track, zone, width)
        .into_iter()
        .map(|at| zone.clock(at))
        .collect()
}

#[test]
fn the_axis_has_full_hours_that_do_not_touch() {
    let night = Track::new(FROM, NOW);
    assert_eq!(
        written(night, ZONE, 420.),
        [
            "00:00", "01:00", "02:00", "03:00", "04:00", "05:00", "06:00", "07:00"
        ]
    );
    assert_eq!(
        written(night, ZONE, 220.),
        ["00:00", "02:00", "04:00", "06:00"]
    );
    // Half an hour from UTC: the hours are the reader's.
    assert_eq!(
        written(night, Zone::Fixed(330), 120.),
        ["06:00", "09:00", "12:00"]
    );
    assert!(written(night, ZONE, 10.).is_empty());
    for width in [0., 41., 200., 900.] {
        let hours = hours(Track::new(Moment(0), NOW), ZONE, width);
        assert!(hours.len() <= 100, "{width}: {}", hours.len());
    }
}

#[test]
fn voiceover_hears_how_a_night_ended() {
    let report = fake::report();
    assert_eq!(
        spoken(&report.lanes[1], "api-tests", ZONE),
        "api-tests: working from 23:42, waits for you from 02:14"
    );
    assert_eq!(
        spoken(&report.lanes[18], "bench-week", ZONE),
        "bench-week: working from 23:33, not recorded from 02:50, working from 03:05"
    );
}
