//! Row swipes when things go wrong: rows that vanish or move, coasts, other
//! devices, and numbers that make no sense.
use yebisu_parity::gesture::{
    ActionSpec, LayoutDirection::LeftToRight, Millis, Phase, RowActions, RowEffect, RowSwipe, Side,
    Source, Step,
};

const WIDTH: f32 = 300.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Pin,
    Rename,
    Close,
}

type Swipe = RowSwipe<&'static str, Act>;
type Effect = RowEffect<&'static str, Act>;

fn spec(id: Act, width: f32, destructive: bool, full_swipe: bool) -> ActionSpec<Act> {
    ActionSpec {
        id,
        width,
        destructive,
        full_swipe,
    }
}

/// Pin on the leading side (80 pt, full swipe), Close on the trailing side
/// (96 pt, destructive, and wrongly marked for a full swipe).
fn actions() -> RowActions<Act> {
    RowActions {
        leading: vec![spec(Act::Pin, 80.0, false, true)],
        trailing: vec![spec(Act::Close, 96.0, true, true)],
    }
}

fn step(source: Source, phase: Phase, dx: f32, dy: f32, at: u64) -> Step {
    Step {
        phase,
        dx,
        dy,
        at: Millis(at),
        source,
    }
}

/// One step of a finger over `row`, left to right.
fn finger(swipe: &mut Swipe, row: &'static str, phase: Phase, dx: f32, at: u64) -> Effect {
    swipe.step(
        &row,
        &actions(),
        WIDTH,
        LeftToRight,
        step(Source::Finger, phase, dx, 0.0, at),
    )
}

/// One step of a trackpad over row "a", left to right.
fn trackpad(swipe: &mut Swipe, phase: Phase, dx: f32, dy: f32, at: u64) -> Effect {
    swipe.step(
        &"a",
        &actions(),
        WIDTH,
        LeftToRight,
        step(Source::Trackpad, phase, dx, dy, at),
    )
}

/// A slow drag of `dx` that begins at `at` and lifts 100 ms later.
fn drag(swipe: &mut Swipe, row: &'static str, dx: f32, at: u64) -> Effect {
    let _ = finger(swipe, row, Phase::Started, dx, at);
    finger(swipe, row, Phase::Ended, 0.0, at + 100)
}

fn opened(row: &'static str, side: Side) -> Effect {
    RowEffect::Opened { row, side }
}

#[test]
fn a_row_that_vanishes_takes_its_swipe_with_it() {
    let mut swipe = Swipe::default();
    let _ = finger(&mut swipe, "a", Phase::Started, 250.0, 0);
    assert!(swipe.retain(|row| *row != "a"));
    assert_eq!(swipe.offset(&"a", Millis(10)), 0.0);
    // The finger is still down, now over the row that took the place.
    assert_eq!(
        finger(&mut swipe, "b", Phase::Moved, 20.0, 20),
        RowEffect::None
    );
    assert_eq!(
        finger(&mut swipe, "b", Phase::Ended, 0.0, 100),
        RowEffect::None
    );
    assert_eq!(swipe.offset(&"b", Millis(100)), 0.0);
    assert_eq!(
        drag(&mut swipe, "b", -90.0, 1_000),
        opened("b", Side::Trailing)
    );
    assert!(!swipe.retain(|_| true));
    assert!(swipe.is_open(&"b"));
    assert!(swipe.retain(|_| false));
    assert_eq!(swipe.open_row(), None);
    assert!(!swipe.is_moving(Millis(1_100)));
}

#[test]
fn rows_that_reorder_under_the_finger_do_not_change_what_it_holds() {
    let mut swipe = Swipe::default();
    let _ = finger(&mut swipe, "a", Phase::Started, 100.0, 0);
    let other = RowActions {
        leading: vec![spec(Act::Rename, 10.0, false, true)],
        trailing: Vec::new(),
    };
    let mut over_b = |phase, dx, at| {
        swipe.step(
            &"b",
            &other,
            50.0,
            LeftToRight,
            step(Source::Finger, phase, dx, 0.0, at),
        )
    };
    assert_eq!(over_b(Phase::Moved, 90.0, 50), RowEffect::Redraw);
    assert_eq!(
        over_b(Phase::Ended, 0.0, 150),
        RowEffect::Commit {
            row: "a",
            action: Act::Pin
        }
    );
    assert_eq!(swipe.offset(&"b", Millis(150)), 0.0);
}

#[test]
fn a_trackpads_coast_opens_a_row_but_never_runs_an_action() {
    let mut swipe = Swipe::default();
    assert_eq!(
        trackpad(&mut swipe, Phase::Started, 3.0, 1.0, 0),
        RowEffect::None,
        "too little to know the axis"
    );
    assert_eq!(
        trackpad(&mut swipe, Phase::Moved, 17.0, 2.0, 16),
        RowEffect::Redraw
    );
    assert_eq!(swipe.offset(&"a", Millis(16)), 20.0);
    assert_eq!(
        trackpad(&mut swipe, Phase::Moved, 60.0, 0.0, 32),
        opened("a", Side::Leading)
    );
    for at in 3..20 {
        let _ = trackpad(&mut swipe, Phase::Moved, 60.0, 0.0, at * 16);
    }
    assert_eq!(
        swipe.offset(&"a", Millis(400)),
        80.0,
        "stops at its buttons"
    );
    assert_eq!(swipe.armed(&"a"), None);
    assert_eq!(
        trackpad(&mut swipe, Phase::Ended, 0.0, 0.0, 2_000),
        RowEffect::None
    );
    assert!(swipe.is_open(&"a"));
    // The coast beyond the stop is not remembered: 50 points back close it.
    let _ = trackpad(&mut swipe, Phase::Started, 500.0, 0.0, 3_000);
    let _ = trackpad(&mut swipe, Phase::Moved, 500.0, 0.0, 3_010);
    let _ = trackpad(&mut swipe, Phase::Moved, -50.0, 0.0, 3_100);
    assert_eq!(
        trackpad(&mut swipe, Phase::Ended, 0.0, 0.0, 3_300),
        RowEffect::Closed { row: "a" }
    );
}

#[test]
fn a_mostly_vertical_trackpad_scroll_never_moves_a_row() {
    let mut swipe = Swipe::default();
    let _ = trackpad(&mut swipe, Phase::Started, -4.0, 5.0, 0);
    let _ = trackpad(&mut swipe, Phase::Moved, -4.0, 6.0, 16);
    let _ = trackpad(&mut swipe, Phase::Moved, -200.0, 0.0, 32);
    assert_eq!(swipe.offset(&"a", Millis(32)), 0.0);
    assert_eq!(
        trackpad(&mut swipe, Phase::Ended, 0.0, 0.0, 200),
        RowEffect::None
    );
}

#[test]
fn a_wheel_does_nothing_even_during_a_swipe() {
    let mut swipe = Swipe::default();
    let _ = finger(&mut swipe, "a", Phase::Started, -60.0, 0);
    for phase in [Phase::Started, Phase::Moved, Phase::Ended, Phase::Cancelled] {
        let wheel = step(Source::Wheel, phase, 90.0, 0.0, 10);
        assert_eq!(
            swipe.step(&"a", &actions(), WIDTH, LeftToRight, wheel),
            RowEffect::None
        );
    }
    assert_eq!(swipe.offset(&"a", Millis(10)), -60.0);
}

#[test]
fn a_fingers_coast_after_the_lift_moves_nothing() {
    let mut swipe = Swipe::default();
    let _ = drag(&mut swipe, "a", -60.0, 0);
    assert_eq!(
        finger(&mut swipe, "a", Phase::Moved, 90.0, 116),
        RowEffect::None
    );
    assert_eq!(
        finger(&mut swipe, "a", Phase::Ended, 90.0, 132),
        RowEffect::None
    );
    assert!(swipe.is_open(&"a"));
}

#[test]
fn a_new_touch_replaces_a_swipe_whose_end_was_lost() {
    let mut swipe = Swipe::default();
    let _ = finger(&mut swipe, "a", Phase::Started, 250.0, 0);
    assert_eq!(
        trackpad(&mut swipe, Phase::Moved, -90.0, 0.0, 10),
        RowEffect::None,
        "another device does not move the finger's row"
    );
    assert_eq!(swipe.offset(&"a", Millis(10)), 250.0);
    assert_eq!(
        finger(&mut swipe, "b", Phase::Started, -60.0, 1_000),
        RowEffect::Redraw
    );
    assert_eq!(swipe.offset(&"a", Millis(1_200)), 0.0);
    assert_eq!(
        finger(&mut swipe, "b", Phase::Ended, 0.0, 1_100),
        opened("b", Side::Trailing)
    );
}

#[test]
fn a_row_caught_while_it_slides_continues_from_there() {
    let mut swipe = Swipe::default();
    let _ = drag(&mut swipe, "a", -60.0, 0);
    let sliding = swipe.offset(&"a", Millis(150));
    assert!(sliding < -60.0 && sliding > -96.0);
    let _ = finger(&mut swipe, "a", Phase::Started, 10.0, 150);
    assert_eq!(swipe.offset(&"a", Millis(150)), sliding + 10.0);
}

#[test]
fn a_row_caught_on_its_way_back_from_further_out_does_not_jump() {
    let mut swipe = Swipe::default();
    // 170 points are not a full swipe: it opens, sliding back to 80.
    assert_eq!(drag(&mut swipe, "a", 170.0, 0), opened("a", Side::Leading));
    let sliding = swipe.offset(&"a", Millis(120));
    assert!(sliding > 100.0);
    let _ = finger(&mut swipe, "a", Phase::Started, -10.0, 120);
    assert_eq!(swipe.offset(&"a", Millis(120)), sliding - 10.0);
    let _ = finger(&mut swipe, "a", Phase::Moved, 200.0, 220);
    assert_eq!(swipe.offset(&"a", Millis(220)), sliding, "but no further");
    assert_eq!(swipe.armed(&"a"), None);
    assert_eq!(
        finger(&mut swipe, "a", Phase::Ended, 0.0, 320),
        RowEffect::Redraw
    );
    assert_eq!(swipe.offset(&"a", Millis(520)), 80.0);
}

#[test]
fn a_closing_row_caught_the_other_way_does_not_cross_over() {
    let mut swipe = Swipe::default();
    let _ = drag(&mut swipe, "a", 60.0, 0);
    assert!(swipe.close_all(Millis(1_000)));
    let _ = finger(&mut swipe, "a", Phase::Started, -200.0, 1_050);
    assert_eq!(swipe.offset(&"a", Millis(1_050)), 0.0);
    assert_eq!(
        finger(&mut swipe, "a", Phase::Ended, 0.0, 1_150),
        RowEffect::None
    );
    assert_eq!(swipe.open_row(), None);
}

#[test]
fn a_trackpads_short_gestures_still_say_that_rows_moved() {
    // A lost end: the row goes back although the new gesture has no axis yet.
    let mut swipe = Swipe::default();
    let _ = finger(&mut swipe, "a", Phase::Started, 50.0, 0);
    assert_eq!(
        trackpad(&mut swipe, Phase::Started, 2.0, 0.0, 100),
        RowEffect::Redraw
    );
    let _ = trackpad(&mut swipe, Phase::Cancelled, 0.0, 0.0, 110);
    // The axis is only clear at the lift: "b" closes and "a" stays closed.
    let _ = drag(&mut swipe, "b", -90.0, 1_000);
    let _ = trackpad(&mut swipe, Phase::Started, 3.0, 0.0, 2_000);
    assert_eq!(
        trackpad(&mut swipe, Phase::Ended, 20.0, 0.0, 2_100),
        RowEffect::Closed { row: "b" }
    );
}

#[test]
fn close_all_also_ends_a_swipe_under_way() {
    let mut swipe = Swipe::default();
    assert!(!swipe.close_all(Millis(0)));
    let _ = finger(&mut swipe, "a", Phase::Started, 250.0, 0);
    assert!(swipe.close_all(Millis(10)));
    assert_eq!(
        finger(&mut swipe, "a", Phase::Ended, 0.0, 100),
        RowEffect::None,
        "its action does not run"
    );
    let _ = drag(&mut swipe, "a", -60.0, 1_000);
    assert!(swipe.close_all(Millis(2_000)));
    assert!(!swipe.is_open(&"a"));
    assert_eq!(swipe.offset(&"a", Millis(2_200)), 0.0);
}

#[test]
fn deltas_that_are_not_movements_do_not_move_a_row() {
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::MAX, 5.0e3] {
        let mut swipe = Swipe::default();
        assert_eq!(
            finger(&mut swipe, "a", Phase::Started, bad, 0),
            RowEffect::None
        );
        let _ = finger(&mut swipe, "a", Phase::Moved, 60.0, 50);
        let _ = finger(&mut swipe, "a", Phase::Moved, bad, 60);
        assert_eq!(swipe.offset(&"a", Millis(60)), 60.0, "{bad}");
        assert_eq!(
            finger(&mut swipe, "a", Phase::Ended, bad, 200),
            opened("a", Side::Leading)
        );
    }
}

#[test]
fn a_row_with_no_width_does_not_move() {
    for width in [0.0, -300.0, f32::NAN, f32::INFINITY] {
        let mut swipe = Swipe::default();
        for (phase, dx, at) in [
            (Phase::Started, 60.0, 0),
            (Phase::Moved, 200.0, 50),
            (Phase::Ended, 0.0, 200),
        ] {
            let finger = step(Source::Finger, phase, dx, 0.0, at);
            assert_eq!(
                swipe.step(&"a", &actions(), width, LeftToRight, finger),
                RowEffect::None,
                "{width}"
            );
            assert_eq!(swipe.offset(&"a", Millis(at)), 0.0);
        }
    }
}

#[test]
fn a_side_without_actions_does_not_move_and_bad_widths_count_as_nothing() {
    let actions = RowActions {
        leading: Vec::new(),
        trailing: vec![
            spec(Act::Close, f32::NAN, false, false),
            spec(Act::Rename, -40.0, false, false),
            spec(Act::Pin, 70.0, false, false),
        ],
    };
    assert_eq!(actions.room(Side::Leading, WIDTH), 0.0);
    assert_eq!(actions.room(Side::Trailing, WIDTH), 70.0);
    assert_eq!(actions.room(Side::Trailing, 50.0), 50.0);
    assert_eq!(actions.room(Side::Trailing, f32::NAN), 0.0);
    let mut swipe = Swipe::default();
    let right = step(Source::Finger, Phase::Started, 200.0, 0.0, 0);
    assert_eq!(
        swipe.step(&"a", &actions, WIDTH, LeftToRight, right),
        RowEffect::None
    );
    assert_eq!(swipe.offset(&"a", Millis(0)), 0.0);
}

#[test]
fn only_the_first_few_actions_of_a_side_are_shown() {
    let actions = RowActions {
        leading: vec![spec(Act::Rename, 10.0, false, false); 1_000],
        trailing: Vec::new(),
    };
    assert_eq!(actions.shown(Side::Leading).len(), 4);
    assert!(actions.shown(Side::Trailing).is_empty());
    assert_eq!(actions.room(Side::Leading, WIDTH), 40.0);
}

#[test]
fn a_clock_that_goes_back_ends_the_slide() {
    let mut swipe = Swipe::default();
    let _ = drag(&mut swipe, "a", -60.0, 1_000_000);
    assert!(!swipe.is_moving(Millis(5)));
    assert_eq!(swipe.offset(&"a", Millis(5)), -96.0);
}

#[test]
fn a_thousand_quick_swipes_leave_one_open_row_and_nothing_moving() {
    let mut swipe = RowSwipe::<String, Act>::default();
    for index in 0..1_000 {
        let row = format!("行-{index}-🐑-שלום");
        for (phase, dx) in [(Phase::Started, -90.0), (Phase::Ended, 0.0)] {
            let finger = step(Source::Finger, phase, dx, 0.0, 50);
            let _ = swipe.step(&row, &actions(), WIDTH, LeftToRight, finger);
        }
    }
    let last = "行-999-🐑-שלום".to_owned();
    assert_eq!(swipe.open_row(), Some((&last, Side::Trailing)));
    assert_eq!(swipe.offset(&"行-0-🐑-שלום".to_owned(), Millis(50)), 0.0);
    assert!(swipe.is_moving(Millis(249)));
    assert!(!swipe.is_moving(Millis(250)));
}
