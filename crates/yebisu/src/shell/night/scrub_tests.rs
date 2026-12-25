use super::*;

const RAIL: Rail = Rail {
    left: 100.,
    width: 1000.,
    middle: 700.,
};

/// Ten hours: 36 seconds for each point.
fn night() -> Track {
    Track::new(Moment(1_000_000), Moment(37_000_000))
}

#[test]
fn a_position_and_its_moment_are_the_same_place() {
    let track = night();
    for fraction in [0., 0.25, 0.5, 1.] {
        let at = track.moment(fraction);
        assert!((track.fraction(at) - fraction).abs() < 0.0001, "{fraction}");
    }
    assert_eq!(track.moment(-3.), track.from);
    assert_eq!(track.moment(7.), track.to);
    assert_eq!(track.moment(f32::NAN), track.from);
    assert_eq!(track.fraction(Moment(0)), 0.);
    // A recording of one moment still answers.
    let point = Track::new(Moment(5), Moment(5));
    assert_eq!(point.fraction(Moment(5)), 0.);
    assert_eq!(point.moment(1.), Moment(6));
}

#[test]
fn a_drag_on_the_track_stays_under_the_finger() {
    let track = night();
    let mut drag = Drag::start(track, RAIL, 200., track.from);
    assert_eq!(drag.at(track), track.moment(0.1));
    assert_eq!(drag.follow(track, RAIL, 600., 700.), track.moment(0.5));
    assert_eq!(drag.hint(), None);
    // Past the edges it stops, and comes back with the finger.
    assert_eq!(drag.follow(track, RAIL, 5_000., 700.), track.to);
}

#[test]
fn a_finger_away_from_the_track_drags_finer() {
    let track = night();
    let mut drag = Drag::start(track, RAIL, 600., track.from);
    let start = drag.at(track);
    // 90 points beyond the band: an eighth.
    let fine = drag.follow(track, RAIL, 610., 700. - FULL_WITHIN - 90.);
    assert_eq!(fine.since(start), 45_000);
    assert_eq!(drag.hint().as_deref(), Some("1/8 speed"));
    // Below the track it is the same as above it.
    assert_eq!(speed(134.), speed(-134.));
    // Moving only up or down changes nothing but the speed.
    assert_eq!(drag.follow(track, RAIL, 610., 0.), fine);
    assert!(drag.speed >= FINEST);
    // One point is then half a second of ten hours.
    assert!(drag.follow(track, RAIL, 611., 0.).since(fine) < 600);
}

#[test]
fn bars_keep_short_bursts_and_survive_any_width() {
    let mut buckets = vec![0; 1000];
    buckets[501] = 1_000_000;
    buckets[10] = 1;
    let shown = bars(&buckets, 100);
    assert_eq!(shown.len(), 100);
    assert_eq!(shown[50], 1.);
    assert!(shown[1] > 0. && shown[1] < 0.2, "{}", shown[1]);
    assert_eq!(shown.iter().filter(|bar| **bar > 0.).count(), 2);
    assert_eq!(bars(&[3, 5], 7).len(), 7);
    assert_eq!(bars(&[], 3), vec![0.; 3]);
    assert!(bars(&buckets, 0).is_empty());
}
