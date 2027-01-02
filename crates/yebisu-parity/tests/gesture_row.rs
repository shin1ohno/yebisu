//! A row that slides sideways to show its actions.
use yebisu_parity::gesture::{
    ActionSpec,
    LayoutDirection::{self, LeftToRight, RightToLeft},
    Millis, Phase, RowActions, RowEffect, RowSwipe, Side, Source, Step,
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

/// A slow drag of `dx` that begins at `at` and lifts 100 ms later.
fn drag(swipe: &mut Swipe, row: &'static str, dx: f32, at: u64) -> Effect {
    let _ = finger(swipe, row, Phase::Started, dx, at);
    finger(swipe, row, Phase::Ended, 0.0, at + 100)
}

fn opened(row: &'static str, side: Side) -> Effect {
    RowEffect::Opened { row, side }
}

#[test]
fn past_half_the_buttons_the_row_opens_and_slides_there() {
    let mut swipe = Swipe::default();
    assert_eq!(
        finger(&mut swipe, "a", Phase::Started, -20.0, 0),
        RowEffect::Redraw
    );
    assert_eq!(swipe.offset(&"a", Millis(0)), -20.0);
    assert_eq!(
        finger(&mut swipe, "a", Phase::Moved, -30.0, 100),
        RowEffect::Redraw
    );
    assert_eq!(swipe.offset(&"a", Millis(100)), -50.0, "one to one");
    assert_eq!(
        finger(&mut swipe, "a", Phase::Ended, 0.0, 200),
        opened("a", Side::Trailing)
    );
    assert!(swipe.is_open(&"a"));
    assert!(!swipe.is_open(&"b"));
    assert_eq!(swipe.open_row(), Some((&"a", Side::Trailing)));
    assert_eq!(swipe.offset(&"a", Millis(200)), -50.0);
    assert_eq!(swipe.offset(&"a", Millis(300)), -90.25, "eases out");
    assert!(swipe.is_moving(Millis(399)));
    assert_eq!(swipe.offset(&"a", Millis(400)), -96.0);
    assert!(!swipe.is_moving(Millis(400)));
    assert_eq!(swipe.offset(&"b", Millis(400)), 0.0);
}

#[test]
fn at_half_or_less_the_row_closes_again() {
    let mut swipe = Swipe::default();
    assert_eq!(drag(&mut swipe, "a", -48.0, 0), RowEffect::Redraw);
    assert!(!swipe.is_open(&"a"));
    assert_eq!(swipe.offset(&"a", Millis(100)), -48.0);
    assert_eq!(swipe.offset(&"a", Millis(300)), 0.0);
    assert_eq!(
        drag(&mut swipe, "a", -48.5, 1_000),
        opened("a", Side::Trailing)
    );
}

#[test]
fn a_flick_opens_before_half() {
    let flick = |per_step: f32, lift: u64| {
        let mut swipe = Swipe::default();
        let _ = finger(&mut swipe, "a", Phase::Started, -10.0, 0);
        let _ = finger(&mut swipe, "a", Phase::Moved, per_step, 10);
        let _ = finger(&mut swipe, "a", Phase::Moved, per_step, 20);
        finger(&mut swipe, "a", Phase::Ended, 0.0, lift)
    };
    // 6 points in 20 ms are 300 points a second: not over the limit.
    assert_eq!(flick(-3.0, 25), RowEffect::Redraw);
    assert_eq!(flick(-4.0, 25), opened("a", Side::Trailing));
    assert_eq!(
        flick(-4.0, 61),
        RowEffect::Redraw,
        "a finger that rested before the lift does not flick"
    );
}

#[test]
fn a_flick_on_the_wrong_side_of_the_start_does_not_open() {
    let mut swipe = Swipe::default();
    let _ = finger(&mut swipe, "a", Phase::Started, 20.0, 0);
    let _ = finger(&mut swipe, "a", Phase::Moved, -90.0, 10);
    let _ = finger(&mut swipe, "a", Phase::Moved, 20.0, 60);
    let _ = finger(&mut swipe, "a", Phase::Moved, 20.0, 70);
    assert_eq!(swipe.offset(&"a", Millis(70)), 0.0);
    assert_eq!(
        finger(&mut swipe, "a", Phase::Ended, 0.0, 75),
        RowEffect::None
    );
}

#[test]
fn only_the_last_movement_before_the_lift_makes_a_flick() {
    let lift = |moves: &[(f32, u64)], at: u64| {
        let mut swipe = Swipe::default();
        let _ = finger(&mut swipe, "a", Phase::Started, -5.0, 0);
        for (dx, at) in moves {
            let _ = finger(&mut swipe, "a", Phase::Moved, *dx, *at);
        }
        finger(&mut swipe, "a", Phase::Ended, 0.0, at)
    };
    // Fast, a rest of 45 ms, then slow.
    assert_eq!(
        lift(&[(-30.0, 10), (-1.0, 55), (-1.0, 65)], 70),
        RowEffect::Redraw
    );
    // Fast more than 100 ms ago, slow since then.
    let slow = [(-38.0, 5), (-1.0, 40), (-1.0, 70), (-1.0, 100), (-1.0, 130)];
    assert_eq!(lift(&slow, 135), RowEffect::Redraw);
}

#[test]
fn a_flick_towards_a_side_without_actions_opens_nothing() {
    let mut swipe = Swipe::default();
    let actions = RowActions {
        leading: Vec::new(),
        ..actions()
    };
    for (phase, at) in [
        (Phase::Started, 0),
        (Phase::Moved, 10),
        (Phase::Moved, 20),
        (Phase::Ended, 25),
    ] {
        let finger = step(Source::Finger, phase, 40.0, 0.0, at);
        assert_eq!(
            swipe.step(&"a", &actions, WIDTH, LeftToRight, finger),
            RowEffect::None
        );
    }
    assert_eq!(swipe.open_row(), None);
}

#[test]
fn steps_that_arrive_together_are_not_a_flick() {
    let mut swipe = Swipe::default();
    let _ = finger(&mut swipe, "a", Phase::Started, -10.0, 5);
    let _ = finger(&mut swipe, "a", Phase::Moved, -20.0, 5);
    let _ = finger(&mut swipe, "a", Phase::Moved, -10.0, 6);
    assert_eq!(
        finger(&mut swipe, "a", Phase::Ended, 0.0, 6),
        RowEffect::Redraw
    );
}

#[test]
fn a_full_swipe_runs_its_action_and_the_row_goes_back() {
    let mut swipe = Swipe::default();
    let _ = finger(&mut swipe, "a", Phase::Started, 20.0, 0);
    let _ = finger(&mut swipe, "a", Phase::Moved, 160.0, 50);
    assert_eq!(swipe.armed(&"a"), None, "180 of 300 points is not over 60%");
    let _ = finger(&mut swipe, "a", Phase::Moved, 1.0, 60);
    assert_eq!(swipe.armed(&"a"), Some(Act::Pin));
    assert_eq!(swipe.armed(&"b"), None);
    assert_eq!(swipe.offset(&"a", Millis(60)), 181.0);
    assert_eq!(
        finger(&mut swipe, "a", Phase::Ended, 0.0, 200),
        RowEffect::Commit {
            row: "a",
            action: Act::Pin
        }
    );
    assert!(!swipe.is_open(&"a"));
    assert_eq!(swipe.offset(&"a", Millis(400)), 0.0);
    assert_eq!(swipe.armed(&"a"), None);
}

#[test]
fn at_the_limit_or_dragged_back_a_full_swipe_only_opens() {
    let mut swipe = Swipe::default();
    assert_eq!(drag(&mut swipe, "a", 180.0, 0), opened("a", Side::Leading));
    let mut swipe = Swipe::default();
    let _ = finger(&mut swipe, "a", Phase::Started, 250.0, 0);
    let _ = finger(&mut swipe, "a", Phase::Moved, -150.0, 300);
    assert_eq!(
        finger(&mut swipe, "a", Phase::Ended, 0.0, 400),
        opened("a", Side::Leading)
    );
    let mut swipe = Swipe::default();
    let _ = finger(&mut swipe, "a", Phase::Started, 250.0, 0);
    let _ = finger(&mut swipe, "a", Phase::Moved, -10.0, 10);
    let _ = finger(&mut swipe, "a", Phase::Moved, -10.0, 20);
    assert_eq!(
        finger(&mut swipe, "a", Phase::Ended, 0.0, 25),
        RowEffect::Redraw,
        "flicked back to closed"
    );
    assert!(!swipe.is_open(&"a"));
}

#[test]
fn a_destructive_action_never_runs_on_a_full_swipe() {
    let mut swipe = Swipe::default();
    let _ = finger(&mut swipe, "a", Phase::Started, -290.0, 0);
    assert_eq!(swipe.armed(&"a"), None);
    assert_eq!(swipe.offset(&"a", Millis(0)), -96.0, "stops at its buttons");
    assert_eq!(
        finger(&mut swipe, "a", Phase::Ended, 0.0, 100),
        opened("a", Side::Trailing)
    );
}

#[test]
fn a_narrow_row_does_not_run_an_action_while_its_buttons_still_appear() {
    let actions = RowActions {
        leading: vec![
            spec(Act::Pin, 80.0, false, true),
            spec(Act::Rename, 80.0, false, false),
        ],
        trailing: Vec::new(),
    };
    let lift = |dx: f32| {
        let mut swipe = Swipe::default();
        for (phase, dx, at) in [(Phase::Started, dx, 0), (Phase::Ended, 0.0, 100)] {
            let effect = swipe.step(
                &"a",
                &actions,
                200.0,
                LeftToRight,
                step(Source::Finger, phase, dx, 0.0, at),
            );
            if phase == Phase::Ended {
                return effect;
            }
        }
        RowEffect::None
    };
    // 60% of 200 is 120, but the buttons need 160 and 24 more to be passed.
    assert_eq!(lift(150.0), opened("a", Side::Leading));
    assert_eq!(lift(184.0), opened("a", Side::Leading));
    assert_eq!(
        lift(185.0),
        RowEffect::Commit {
            row: "a",
            action: Act::Pin
        }
    );
}

#[test]
fn a_swipe_on_an_open_row_only_closes_it() {
    let mut swipe = Swipe::default();
    let _ = drag(&mut swipe, "a", -90.0, 0);
    // 250 points to the right would run Pin on a closed row.
    let _ = finger(&mut swipe, "a", Phase::Started, 250.0, 1_000);
    assert_eq!(swipe.offset(&"a", Millis(1_000)), 0.0, "never crosses over");
    assert_eq!(swipe.armed(&"a"), None);
    assert_eq!(
        finger(&mut swipe, "a", Phase::Ended, 0.0, 1_100),
        RowEffect::Closed { row: "a" }
    );
    assert!(!swipe.is_open(&"a"));
}

#[test]
fn an_open_row_pulled_further_or_barely_back_stays_open() {
    let mut swipe = Swipe::default();
    let _ = drag(&mut swipe, "a", 60.0, 0);
    let _ = finger(&mut swipe, "a", Phase::Started, 280.0, 1_000);
    assert_eq!(swipe.offset(&"a", Millis(1_000)), 80.0);
    assert_eq!(swipe.armed(&"a"), None);
    assert_eq!(
        finger(&mut swipe, "a", Phase::Ended, 0.0, 1_100),
        RowEffect::None
    );
    assert_eq!(drag(&mut swipe, "a", -30.0, 2_000), RowEffect::Redraw);
    assert!(swipe.is_open(&"a"));
    assert_eq!(swipe.offset(&"a", Millis(2_300)), 80.0);
    assert_eq!(
        drag(&mut swipe, "a", -40.0, 3_000),
        RowEffect::Closed { row: "a" }
    );
}

#[test]
fn a_cancelled_swipe_goes_back_to_where_the_row_was() {
    let mut swipe = Swipe::default();
    let _ = finger(&mut swipe, "a", Phase::Started, 250.0, 0);
    assert_eq!(
        finger(&mut swipe, "a", Phase::Cancelled, 0.0, 50),
        RowEffect::Redraw,
        "no action runs"
    );
    assert_eq!(swipe.offset(&"a", Millis(250)), 0.0);
    let _ = drag(&mut swipe, "a", -90.0, 1_000);
    let _ = finger(&mut swipe, "a", Phase::Started, 80.0, 2_000);
    assert_eq!(swipe.offset(&"a", Millis(2_000)), -16.0);
    assert_eq!(
        finger(&mut swipe, "a", Phase::Cancelled, 0.0, 2_050),
        RowEffect::Redraw
    );
    assert!(swipe.is_open(&"a"));
    assert_eq!(swipe.offset(&"a", Millis(2_250)), -96.0);
    assert_eq!(
        finger(&mut swipe, "a", Phase::Ended, 0.0, 2_300),
        RowEffect::None
    );
}

#[test]
fn only_one_row_is_open() {
    let mut swipe = Swipe::default();
    let _ = drag(&mut swipe, "a", -90.0, 0);
    assert_eq!(
        finger(&mut swipe, "b", Phase::Started, -20.0, 1_000),
        RowEffect::Closed { row: "a" }
    );
    assert!(!swipe.is_open(&"a"));
    assert!(swipe.is_moving(Millis(1_100)));
    let _ = finger(&mut swipe, "b", Phase::Moved, -60.0, 1_100);
    assert_eq!(
        finger(&mut swipe, "b", Phase::Ended, 0.0, 1_200),
        opened("b", Side::Trailing)
    );
    assert_eq!(swipe.offset(&"a", Millis(1_200)), 0.0);
    assert_eq!(swipe.offset(&"b", Millis(1_400)), -96.0);
}

#[test]
fn a_vertical_pan_never_moves_a_row_and_closes_an_open_one() {
    let mut swipe = Swipe::default();
    let vertical = |swipe: &mut Swipe, row: &'static str, at| {
        swipe.step(
            &row,
            &actions(),
            WIDTH,
            LeftToRight,
            step(Source::Finger, Phase::Started, 0.0, 12.0, at),
        )
    };
    assert_eq!(vertical(&mut swipe, "a", 0), RowEffect::None);
    let diagonal = step(Source::Finger, Phase::Started, -60.0, 60.0, 5);
    assert_eq!(
        swipe.step(&"a", &actions(), WIDTH, LeftToRight, diagonal),
        RowEffect::None
    );
    assert_eq!(
        finger(&mut swipe, "a", Phase::Moved, -200.0, 10),
        RowEffect::None
    );
    assert_eq!(
        finger(&mut swipe, "a", Phase::Ended, 0.0, 200),
        RowEffect::None
    );
    let _ = drag(&mut swipe, "a", -90.0, 1_000);
    assert_eq!(
        vertical(&mut swipe, "b", 2_000),
        RowEffect::Closed { row: "a" }
    );
}

#[test]
fn right_to_left_swaps_the_sides() {
    let lift = |dir: LayoutDirection, dx: f32| {
        let mut swipe = Swipe::default();
        let first = step(Source::Finger, Phase::Started, dx, 0.0, 0);
        let last = step(Source::Finger, Phase::Ended, 0.0, 0.0, 100);
        let _ = swipe.step(&"a", &actions(), WIDTH, dir, first);
        let effect = swipe.step(&"a", &actions(), WIDTH, dir, last);
        (effect, swipe.offset(&"a", Millis(300)))
    };
    assert_eq!(
        lift(RightToLeft, -60.0),
        (opened("a", Side::Leading), -80.0)
    );
    assert_eq!(lift(RightToLeft, 60.0), (opened("a", Side::Trailing), 96.0));
    let commit = RowEffect::Commit {
        row: "a",
        action: Act::Pin,
    };
    assert_eq!(lift(RightToLeft, -200.0), (commit.clone(), 0.0));
    assert_eq!(lift(LeftToRight, 200.0), (commit, 0.0));
    assert_eq!(RightToLeft.side(-1.0), Some(Side::Leading));
    assert_eq!(RightToLeft.side(1.0), Some(Side::Trailing));
    assert_eq!(LeftToRight.side(1.0), Some(Side::Leading));
    assert_eq!(LeftToRight.side(0.0), None);
    assert_eq!(LeftToRight.side(f32::NAN), None);
}

#[test]
fn with_reduced_motion_rows_jump() {
    let mut swipe = Swipe::default();
    let _ = drag(&mut swipe, "a", -60.0, 0);
    assert!(swipe.is_moving(Millis(100)));
    swipe.set_reduce_motion(true);
    assert!(!swipe.is_moving(Millis(100)), "a slide under way ends");
    assert_eq!(swipe.offset(&"a", Millis(100)), -96.0);
    let _ = finger(&mut swipe, "b", Phase::Started, 60.0, 1_000);
    assert_eq!(swipe.offset(&"a", Millis(1_000)), 0.0);
    assert_eq!(
        swipe.offset(&"b", Millis(1_000)),
        60.0,
        "the finger still leads"
    );
    let _ = finger(&mut swipe, "b", Phase::Ended, 0.0, 1_100);
    assert_eq!(swipe.offset(&"b", Millis(1_100)), 80.0);
    assert!(swipe.close_all(Millis(1_200)));
    assert_eq!(swipe.offset(&"b", Millis(1_200)), 0.0);
    assert!(!swipe.is_moving(Millis(1_200)));
}
