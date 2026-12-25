use super::{moment, offset, wall, zone};
use yebisu_recall::model::Moment;

#[test]
fn a_date_becomes_a_moment() {
    assert_eq!(wall("1970-01-01T00:00"), Some(0));
    assert_eq!(wall("2026-12-25T07:30"), Some(1_798_183_800_000));
    assert_eq!(wall("2028-02-29 23:59"), Some(1_835_481_540_000));
    for wrong in [
        "",
        "2026-12-25",
        "2026-13-01T00:00",
        "2026-12-25T24:00",
        "26-12-25T07:30",
        "2026-12-25T7:30",
    ] {
        assert_eq!(wall(wrong), None, "{wrong}");
        assert_eq!(moment(wrong), None, "{wrong}");
    }
    assert_eq!(moment("1798183800000"), Some(Moment(1_798_183_800_000)));
}

#[test]
fn local_time_is_that_of_the_moment() {
    let at = Moment(1_798_183_800_000);
    let shift = i64::from(offset(at)) * 60_000;
    let local = 1_798_183_800_000_i64 - shift;
    assert_eq!(
        moment("2026-12-25T07:30").map(|at| at.0 as i64),
        Some(local)
    );
    assert_eq!(
        (zone("+0900"), zone("-0330"), zone("UTC")),
        (Some(540), Some(-210), None)
    );
}
