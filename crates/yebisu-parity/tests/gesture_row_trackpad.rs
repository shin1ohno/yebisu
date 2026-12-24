//! Two fingers on a trackpad over a row. The platform sends the coast as more
//! movement, one step a frame, and `Ended` only when it stops: up to three
//! seconds after the fingers left. A click in between does not stop it.
use yebisu_parity::gesture::{
    ActionSpec, LayoutDirection::LeftToRight, Millis, Phase, RowActions, RowEffect, RowSwipe, Side,
    Source, Step,
};

type Swipe = RowSwipe<&'static str, &'static str>;
type Effect = RowEffect<&'static str, &'static str>;

fn actions() -> RowActions<&'static str> {
    let button = |id| ActionSpec {
        id,
        width: 80.0,
        destructive: false,
        full_swipe: true,
    };
    RowActions {
        leading: vec![button("pin")],
        trailing: vec![button("esc")],
    }
}

fn trackpad(swipe: &mut Swipe, row: &'static str, phase: Phase, dx: f32, at: u64) -> Effect {
    let step = Step {
        phase,
        dx,
        dy: 0.0,
        at: Millis(at),
        source: Source::Trackpad,
    };
    swipe.step(&row, &actions(), 300.0, LeftToRight, step)
}

fn opened(row: &'static str) -> Effect {
    RowEffect::Opened {
        row,
        side: Side::Trailing,
    }
}

/// Row "a" open after a trackpad's flick that ended at 1000 ms.
fn open_a() -> Swipe {
    let mut swipe = Swipe::default();
    let _ = trackpad(&mut swipe, "a", Phase::Started, -50.0, 0);
    let _ = trackpad(&mut swipe, "a", Phase::Moved, -50.0, 16);
    let _ = trackpad(&mut swipe, "a", Phase::Ended, 0.0, 1_000);
    swipe
}

#[test]
fn a_row_all_the_way_open_is_open_while_the_coast_goes_on() {
    let mut swipe = Swipe::default();
    assert_eq!(
        trackpad(&mut swipe, "a", Phase::Started, -50.0, 0),
        RowEffect::Redraw
    );
    assert!(!swipe.is_open(&"a"));
    assert_eq!(
        trackpad(&mut swipe, "a", Phase::Moved, -50.0, 16),
        opened("a")
    );
    assert!(
        swipe.is_open(&"a"),
        "a click on the row now must close it, not go to its pane"
    );
    for at in 2..180 {
        assert_eq!(
            trackpad(&mut swipe, "a", Phase::Moved, -9.0, at * 16),
            RowEffect::None
        );
    }
    assert_eq!(
        trackpad(&mut swipe, "a", Phase::Ended, 0.0, 2_900),
        RowEffect::None,
        "said once"
    );
    assert_eq!(swipe.open_row(), Some((&"a", Side::Trailing)));
}

#[test]
fn a_row_all_the_way_closed_is_closed_while_the_coast_goes_on() {
    let mut swipe = open_a();
    assert_eq!(
        trackpad(&mut swipe, "a", Phase::Started, 50.0, 2_000),
        RowEffect::Redraw
    );
    assert!(swipe.is_open(&"a"));
    assert_eq!(
        trackpad(&mut swipe, "a", Phase::Moved, 50.0, 2_016),
        RowEffect::Closed { row: "a" }
    );
    assert!(!swipe.is_open(&"a"), "a click now goes to its pane");
    assert_eq!(
        trackpad(&mut swipe, "a", Phase::Moved, 50.0, 2_032),
        RowEffect::None
    );
    assert_eq!(
        trackpad(&mut swipe, "a", Phase::Ended, 0.0, 4_000),
        RowEffect::None
    );
    assert_eq!(swipe.offset(&"a", Millis(4_000)), 0.0);
}

#[test]
fn a_click_in_the_coast_closes_the_row_for_good() {
    let mut swipe = Swipe::default();
    let _ = trackpad(&mut swipe, "a", Phase::Started, -50.0, 0);
    let _ = trackpad(&mut swipe, "a", Phase::Moved, -50.0, 16);
    assert!(swipe.close_all(Millis(500)));
    assert_eq!(swipe.offset(&"a", Millis(500)), -80.0, "it slides back");
    assert_eq!(
        trackpad(&mut swipe, "a", Phase::Moved, -9.0, 516),
        RowEffect::None
    );
    assert_eq!(
        trackpad(&mut swipe, "a", Phase::Ended, 0.0, 2_900),
        RowEffect::None
    );
    assert_eq!(swipe.open_row(), None);
    assert_eq!(swipe.offset(&"a", Millis(2_900)), 0.0);
}

#[test]
fn fingers_that_go_back_before_they_lift_close_the_row_again() {
    let mut swipe = Swipe::default();
    let _ = trackpad(&mut swipe, "a", Phase::Started, -100.0, 0);
    assert_eq!(
        trackpad(&mut swipe, "a", Phase::Moved, 60.0, 400),
        RowEffect::Redraw
    );
    assert_eq!(swipe.offset(&"a", Millis(400)), -20.0);
    assert_eq!(
        trackpad(&mut swipe, "a", Phase::Ended, 0.0, 600),
        RowEffect::Closed { row: "a" }
    );
    // The other way: shut, then out again.
    let mut swipe = open_a();
    let _ = trackpad(&mut swipe, "a", Phase::Started, 100.0, 2_000);
    let _ = trackpad(&mut swipe, "a", Phase::Moved, -60.0, 2_400);
    assert_eq!(
        trackpad(&mut swipe, "a", Phase::Ended, 0.0, 2_600),
        opened("a")
    );
}

#[test]
fn one_flick_that_closes_a_row_and_opens_another_says_both() {
    let mut swipe = open_a();
    assert_eq!(
        trackpad(&mut swipe, "b", Phase::Started, -200.0, 2_000),
        RowEffect::Closed { row: "a" }
    );
    assert_eq!(
        trackpad(&mut swipe, "b", Phase::Moved, 0.0, 2_016),
        opened("b")
    );
    assert!(!swipe.is_open(&"a"));
    let mut swipe = open_a();
    let _ = trackpad(&mut swipe, "b", Phase::Started, -200.0, 2_000);
    assert_eq!(
        trackpad(&mut swipe, "b", Phase::Ended, 0.0, 2_016),
        opened("b")
    );
}

#[test]
fn eight_points_are_not_a_clear_way_yet() {
    let mut swipe = Swipe::default();
    assert_eq!(
        trackpad(&mut swipe, "a", Phase::Started, -8.0, 0),
        RowEffect::None
    );
    assert_eq!(
        trackpad(&mut swipe, "a", Phase::Moved, -1.0, 16),
        RowEffect::Redraw
    );
    assert_eq!(swipe.offset(&"a", Millis(16)), -9.0, "none is lost");
}

#[test]
fn a_row_caught_on_its_way_home_after_an_action_rests_at_its_buttons() {
    let mut swipe = Swipe::default();
    for (phase, dx, at) in [(Phase::Started, -250.0, 0), (Phase::Ended, 0.0, 100)] {
        let step = Step {
            phase,
            dx,
            dy: 0.0,
            at: Millis(at),
            source: Source::Finger,
        };
        let _ = swipe.step(&"a", &actions(), 300.0, LeftToRight, step);
    }
    assert!(swipe.offset(&"a", Millis(110)) < -200.0);
    assert_eq!(
        trackpad(&mut swipe, "a", Phase::Started, -10.0, 110),
        opened("a")
    );
    assert_eq!(
        trackpad(&mut swipe, "a", Phase::Cancelled, 0.0, 120),
        RowEffect::Redraw
    );
    assert_eq!(swipe.offset(&"a", Millis(320)), -80.0);
}

#[test]
fn a_side_without_buttons_never_counts_as_open() {
    let mut swipe = Swipe::default();
    let bare = RowActions::default();
    for (phase, at) in [(Phase::Started, 0), (Phase::Moved, 16), (Phase::Ended, 32)] {
        let step = Step {
            phase,
            dx: -50.0,
            dy: 0.0,
            at: Millis(at),
            source: Source::Trackpad,
        };
        assert_eq!(
            swipe.step(&"a", &bare, 300.0, LeftToRight, step),
            RowEffect::None
        );
    }
    assert_eq!(swipe.open_row(), None);
}

#[test]
fn a_finger_that_is_still_down_has_not_opened_the_row() {
    let mut swipe = Swipe::default();
    for (phase, dx) in [(Phase::Started, -100.0), (Phase::Moved, -10.0)] {
        let step = Step {
            phase,
            dx,
            dy: 0.0,
            at: Millis(0),
            source: Source::Finger,
        };
        assert_eq!(
            swipe.step(&"a", &actions(), 300.0, LeftToRight, step),
            RowEffect::Redraw
        );
    }
    assert_eq!(swipe.open_row(), None);
}
