//! Raw pointer points become the steps GPUI makes from the same points.
use yebisu_parity::gesture::{Millis, Phase, Recognized, Recognizer, Source, Step};

const ONE: u64 = 1;
const TWO: u64 = 2;

fn step(phase: Phase, dx: f32, dy: f32, at: u64) -> Recognized {
    Recognized::Step(Step {
        phase,
        dx,
        dy,
        at: Millis(at),
        source: Source::Finger,
    })
}

/// A recognizer with finger `ONE` down at (100, 100) at 0 ms.
fn down() -> Recognizer {
    let mut recognizer = Recognizer::default();
    assert_eq!(
        recognizer.pointer(ONE, Phase::Started, 100.0, 100.0, Millis(0)),
        Recognized::None
    );
    recognizer
}

#[test]
fn a_touch_that_stays_within_the_slop_is_a_tap() {
    let mut touch = down();
    // Exactly 8 points away is still within the slop.
    assert_eq!(
        touch.pointer(ONE, Phase::Moved, 108.0, 100.0, Millis(20)),
        Recognized::None
    );
    assert_eq!(
        touch.pointer(ONE, Phase::Ended, 107.0, 101.0, Millis(60)),
        Recognized::Tap { x: 107.0, y: 101.0 }
    );
    assert_eq!(
        touch.pointer(ONE, Phase::Ended, 107.0, 101.0, Millis(70)),
        Recognized::None,
        "one touch makes one tap"
    );
}

#[test]
fn past_the_slop_the_first_step_carries_the_whole_movement() {
    let mut touch = down();
    assert_eq!(
        touch.pointer(ONE, Phase::Moved, 95.0, 100.0, Millis(8)),
        Recognized::None
    );
    assert_eq!(
        touch.pointer(ONE, Phase::Moved, 88.0, 103.0, Millis(16)),
        step(Phase::Started, -12.0, 0.0, 16)
    );
    assert_eq!(
        touch.pointer(ONE, Phase::Moved, 70.0, 140.0, Millis(24)),
        step(Phase::Moved, -18.0, 0.0, 24),
        "the axis stays locked"
    );
    assert_eq!(
        touch.pointer(ONE, Phase::Ended, 68.0, 150.0, Millis(30)),
        step(Phase::Ended, -2.0, 0.0, 30)
    );
}

#[test]
fn a_diagonal_pan_is_vertical() {
    let mut touch = down();
    assert_eq!(
        touch.pointer(ONE, Phase::Moved, 110.0, 110.0, Millis(16)),
        step(Phase::Started, 0.0, 10.0, 16)
    );
}

#[test]
fn a_cancelled_pan_ends_with_a_cancelled_step_and_a_cancelled_tap_with_nothing() {
    let mut touch = down();
    assert_eq!(
        touch.pointer(ONE, Phase::Moved, 60.0, 100.0, Millis(16)),
        step(Phase::Started, -40.0, 0.0, 16)
    );
    assert_eq!(
        touch.pointer(ONE, Phase::Cancelled, 0.0, 0.0, Millis(20)),
        step(Phase::Cancelled, 0.0, 0.0, 20)
    );
    let mut touch = down();
    assert_eq!(
        touch.pointer(ONE, Phase::Cancelled, 100.0, 100.0, Millis(20)),
        Recognized::None
    );
    assert_eq!(
        touch.pointer(ONE, Phase::Ended, 100.0, 100.0, Millis(30)),
        Recognized::None
    );
}

#[test]
fn a_second_finger_is_ignored_while_the_first_is_down() {
    let mut touch = down();
    assert_eq!(
        touch.pointer(TWO, Phase::Started, 200.0, 200.0, Millis(4)),
        Recognized::None
    );
    assert_eq!(
        touch.pointer(TWO, Phase::Moved, 10.0, 200.0, Millis(8)),
        Recognized::None
    );
    assert_eq!(
        touch.pointer(ONE, Phase::Moved, 80.0, 100.0, Millis(16)),
        step(Phase::Started, -20.0, 0.0, 16)
    );
    assert_eq!(
        touch.pointer(TWO, Phase::Ended, 10.0, 200.0, Millis(20)),
        Recognized::None,
        "the other finger's lift does not end the pan"
    );
    assert_eq!(
        touch.pointer(ONE, Phase::Ended, 80.0, 100.0, Millis(24)),
        step(Phase::Ended, 0.0, 0.0, 24)
    );
}

#[test]
fn a_finger_left_from_an_earlier_pair_does_not_start_anything() {
    let mut touch = down();
    let _ = touch.pointer(TWO, Phase::Started, 200.0, 200.0, Millis(4));
    let _ = touch.pointer(ONE, Phase::Ended, 100.0, 100.0, Millis(10));
    assert_eq!(
        touch.pointer(TWO, Phase::Moved, 20.0, 200.0, Millis(20)),
        Recognized::None
    );
    assert_eq!(
        touch.pointer(TWO, Phase::Ended, 20.0, 200.0, Millis(30)),
        Recognized::None
    );
}

#[test]
fn a_finger_at_rest_for_half_a_second_is_one_long_press() {
    let mut touch = down();
    let _ = touch.pointer(ONE, Phase::Moved, 103.0, 100.0, Millis(100));
    assert_eq!(touch.tick(Millis(499)), Recognized::None);
    assert_eq!(
        touch.tick(Millis(500)),
        Recognized::LongPress { x: 100.0, y: 100.0 }
    );
    assert_eq!(touch.tick(Millis(600)), Recognized::None);
    assert_eq!(
        touch.pointer(ONE, Phase::Moved, 10.0, 100.0, Millis(620)),
        Recognized::None,
        "a long press never becomes a swipe"
    );
    assert_eq!(
        touch.pointer(ONE, Phase::Ended, 10.0, 100.0, Millis(640)),
        Recognized::None,
        "or a tap"
    );
}

#[test]
fn a_pan_is_never_a_long_press_and_without_a_tick_a_slow_touch_is_a_tap() {
    let mut touch = down();
    let _ = touch.pointer(ONE, Phase::Moved, 80.0, 100.0, Millis(16));
    assert_eq!(touch.tick(Millis(900)), Recognized::None);
    let mut touch = down();
    assert_eq!(
        touch.pointer(ONE, Phase::Ended, 100.0, 100.0, Millis(900)),
        Recognized::Tap { x: 100.0, y: 100.0 }
    );
    assert_eq!(Recognizer::default().tick(Millis(900)), Recognized::None);
}

#[test]
fn points_that_are_not_places_are_ignored() {
    let mut touch = Recognizer::default();
    assert_eq!(
        touch.pointer(ONE, Phase::Started, f32::NAN, 100.0, Millis(0)),
        Recognized::None
    );
    assert_eq!(
        touch.pointer(ONE, Phase::Ended, 100.0, 100.0, Millis(5)),
        Recognized::None,
        "nothing started"
    );
    let mut touch = down();
    for x in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1.0e30] {
        assert_eq!(
            touch.pointer(ONE, Phase::Moved, x, 100.0, Millis(8)),
            Recognized::None
        );
    }
    assert_eq!(
        touch.pointer(ONE, Phase::Moved, 80.0, 100.0, Millis(16)),
        step(Phase::Started, -20.0, 0.0, 16)
    );
    assert_eq!(
        touch.pointer(ONE, Phase::Ended, f32::NAN, f32::NAN, Millis(20)),
        step(Phase::Ended, 0.0, 0.0, 20),
        "a lift still ends the pan, where the finger last was"
    );
}

#[test]
fn a_touch_whose_end_was_lost_does_not_block_the_next_one() {
    let mut touch = down();
    let _ = touch.pointer(ONE, Phase::Moved, 80.0, 100.0, Millis(16));
    assert_eq!(
        touch.pointer(ONE, Phase::Started, 50.0, 50.0, Millis(900)),
        step(Phase::Cancelled, 0.0, 0.0, 900),
        "the same finger went down again, so the old pan is over"
    );
    assert_eq!(
        touch.pointer(ONE, Phase::Ended, 50.0, 50.0, Millis(950)),
        Recognized::Tap { x: 50.0, y: 50.0 }
    );
    let mut touch = down();
    let _ = touch.pointer(ONE, Phase::Moved, 80.0, 100.0, Millis(16));
    assert_eq!(
        touch.cancel(Millis(30)),
        step(Phase::Cancelled, 0.0, 0.0, 30)
    );
    assert_eq!(touch.cancel(Millis(40)), Recognized::None);
}
