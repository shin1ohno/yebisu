//! The header swipe that turns to the next or the previous pane.
use yebisu_parity::gesture::{
    LayoutDirection::{self, LeftToRight, RightToLeft},
    Millis, PageSwipe, PageTurn, Phase, Source, Step,
};

fn step(source: Source, phase: Phase, dx: f32, dy: f32, at: u64) -> Step {
    Step {
        phase,
        dx,
        dy,
        at: Millis(at),
        source,
    }
}

/// Every answer to a gesture made of `moves`, then a lift with no movement.
fn swipe(
    source: Source,
    dir: LayoutDirection,
    panes: usize,
    moves: &[(f32, f32)],
) -> Vec<Option<PageTurn>> {
    let mut pages = PageSwipe::default();
    let mut at = 0;
    let mut turns = Vec::new();
    for (index, (dx, dy)) in moves.iter().enumerate() {
        let phase = if index == 0 {
            Phase::Started
        } else {
            Phase::Moved
        };
        turns.push(pages.step(panes, dir, step(source, phase, *dx, *dy, at)));
        at += 16;
    }
    turns.push(pages.step(panes, dir, step(source, Phase::Ended, 0.0, 0.0, at)));
    turns
}

#[test]
fn a_finger_turns_at_the_lift_after_32_points() {
    let finger = |moves: &[(f32, f32)]| swipe(Source::Finger, LeftToRight, 3, moves);
    assert_eq!(
        finger(&[(-12.0, 0.0), (-20.0, 0.0)]),
        [None, None, Some(PageTurn::Next)]
    );
    assert_eq!(
        finger(&[(12.0, 0.0), (20.0, 0.0)]),
        [None, None, Some(PageTurn::Previous)]
    );
    assert_eq!(
        finger(&[(-12.0, 0.0), (-19.0, 0.0)]),
        [None, None, None],
        "31 points are not a swipe"
    );
    assert_eq!(
        finger(&[(-60.0, 0.0), (50.0, 0.0)]),
        [None, None, None],
        "dragging back cancels"
    );
}

#[test]
fn right_to_left_mirrors_the_turn() {
    let finger = |dx: f32| swipe(Source::Finger, RightToLeft, 2, &[(dx, 0.0)]);
    assert_eq!(finger(-40.0), [None, Some(PageTurn::Previous)]);
    assert_eq!(finger(40.0), [None, Some(PageTurn::Next)]);
}

#[test]
fn one_pane_or_none_never_turns() {
    for panes in [0, 1] {
        assert_eq!(
            swipe(Source::Finger, LeftToRight, panes, &[(-200.0, 0.0)]),
            [None, None]
        );
        assert_eq!(
            swipe(Source::Trackpad, LeftToRight, panes, &[(-200.0, 0.0)]),
            [None, None]
        );
    }
}

#[test]
fn a_vertical_pan_never_turns() {
    assert_eq!(
        swipe(Source::Finger, LeftToRight, 2, &[(0.0, 12.0), (-90.0, 0.0)]),
        [None, None, None]
    );
    assert_eq!(
        swipe(
            Source::Trackpad,
            LeftToRight,
            2,
            &[(-3.0, 9.0), (-90.0, 0.0)]
        ),
        [None, None, None]
    );
    assert_eq!(
        swipe(
            Source::Trackpad,
            LeftToRight,
            2,
            &[(-10.0, 0.0), (-25.0, 60.0)]
        ),
        [None, None, None],
        "it begins sideways but goes mostly down"
    );
    assert_eq!(
        swipe(Source::Finger, LeftToRight, 2, &[(-40.0, 40.0)]),
        [None, None]
    );
}

#[test]
fn a_cancelled_swipe_turns_nothing() {
    let mut pages = PageSwipe::default();
    let finger = |phase, dx, at| step(Source::Finger, phase, dx, 0.0, at);
    assert_eq!(
        pages.step(2, LeftToRight, finger(Phase::Started, -80.0, 0)),
        None
    );
    assert_eq!(
        pages.step(2, LeftToRight, finger(Phase::Cancelled, 0.0, 16)),
        None
    );
    assert_eq!(
        pages.step(2, LeftToRight, finger(Phase::Ended, 0.0, 32)),
        None
    );
    let _ = pages.step(2, LeftToRight, finger(Phase::Started, -80.0, 100));
    pages.reset();
    assert_eq!(
        pages.step(2, LeftToRight, finger(Phase::Ended, 0.0, 116)),
        None,
        "a popup that opened in between resets it"
    );
}

#[test]
fn a_trackpad_turns_once_and_its_coast_turns_nothing() {
    let turns = swipe(
        Source::Trackpad,
        LeftToRight,
        5,
        &[
            (-2.0, 1.0),
            (-20.0, 2.0),
            (-15.0, 0.0),
            (-60.0, 0.0),
            (-300.0, 0.0),
            (-80.0, 0.0),
        ],
    );
    assert_eq!(
        turns,
        [None, None, Some(PageTurn::Next), None, None, None, None]
    );
}

#[test]
fn a_fingers_coast_after_the_lift_turns_nothing() {
    let mut pages = PageSwipe::default();
    let finger = |phase, dx, at| step(Source::Finger, phase, dx, 0.0, at);
    let _ = pages.step(2, LeftToRight, finger(Phase::Started, -40.0, 0));
    assert_eq!(
        pages.step(2, LeftToRight, finger(Phase::Ended, 0.0, 16)),
        Some(PageTurn::Next)
    );
    assert_eq!(
        pages.step(2, LeftToRight, finger(Phase::Moved, -200.0, 32)),
        None
    );
    assert_eq!(
        pages.step(2, LeftToRight, finger(Phase::Ended, -200.0, 48)),
        None
    );
}

#[test]
fn a_short_swipe_and_its_coast_turn_nothing() {
    let mut pages = PageSwipe::default();
    for (phase, dx) in [
        (Phase::Started, -20.0),
        (Phase::Ended, 0.0),
        (Phase::Moved, -200.0),
        (Phase::Ended, -200.0),
    ] {
        let finger = step(Source::Finger, phase, dx, 0.0, 0);
        assert_eq!(pages.step(2, LeftToRight, finger), None);
    }
}

#[test]
fn a_wheel_never_turns() {
    assert_eq!(
        swipe(Source::Wheel, LeftToRight, 2, &[(-40.0, 0.0), (-40.0, 0.0)]),
        [None, None, None]
    );
}

#[test]
fn another_source_neither_ends_nor_feeds_a_swipe() {
    let mut pages = PageSwipe::default();
    let _ = pages.step(
        2,
        LeftToRight,
        step(Source::Finger, Phase::Started, -20.0, 0.0, 0),
    );
    for phase in [Phase::Moved, Phase::Cancelled, Phase::Ended] {
        assert_eq!(
            pages.step(2, LeftToRight, step(Source::Trackpad, phase, -90.0, 0.0, 8)),
            None
        );
    }
    let _ = pages.step(
        2,
        LeftToRight,
        step(Source::Wheel, Phase::Started, 9.0, 0.0, 9),
    );
    assert_eq!(
        pages.step(
            2,
            LeftToRight,
            step(Source::Finger, Phase::Ended, -20.0, 0.0, 16)
        ),
        Some(PageTurn::Next)
    );
}

#[test]
fn the_longest_step_that_counts_is_4096_points() {
    let finger = |dx: f32| swipe(Source::Finger, LeftToRight, 2, &[(dx, 0.0)]);
    assert_eq!(finger(-4096.0), [None, Some(PageTurn::Next)]);
    assert_eq!(finger(-4097.0), [None, None]);
}

#[test]
fn deltas_that_are_not_movements_turn_nothing() {
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::MIN, -5.0e3] {
        for source in [Source::Finger, Source::Trackpad] {
            assert_eq!(
                swipe(source, LeftToRight, 2, &[(bad, 0.0), (-10.0, 0.0)]),
                [None, None, None],
                "{bad}"
            );
        }
    }
}
