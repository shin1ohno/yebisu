//! The left swipe over the terminal that sends Esc.
use yebisu_parity::gesture::{
    EscapeContext, EscapeEffect, EscapeSwipe, Millis, Phase, Source, Step,
};

const PLAIN: EscapeContext = EscapeContext {
    enabled: true,
    reads_mouse: false,
    start_x: 500.0,
    window_width: 1024.0,
};
const MOUSE: EscapeContext = EscapeContext {
    reads_mouse: true,
    ..PLAIN
};

fn finger(phase: Phase, dx: f32, at: u64) -> Step {
    Step {
        phase,
        dx,
        dy: 0.0,
        at: Millis(at),
        source: Source::Finger,
    }
}

/// The effects of a finger's `moves`, then a lift at `lift` ms.
fn swipe(cx: &EscapeContext, moves: &[(f32, u64)], lift: u64) -> Vec<EscapeEffect> {
    let mut escape = EscapeSwipe::default();
    let mut effects = moves
        .iter()
        .enumerate()
        .map(|(index, (dx, at))| {
            let phase = if index == 0 {
                Phase::Started
            } else {
                Phase::Moved
            };
            escape.step(cx, finger(phase, *dx, *at))
        })
        .collect::<Vec<_>>();
    effects.push(escape.step(cx, finger(Phase::Ended, 0.0, lift)));
    effects
}

#[test]
fn a_quick_left_swipe_sends_one_escape_at_the_lift() {
    assert_eq!(
        swipe(&PLAIN, &[(-16.0, 0), (-32.0, 40), (-16.0, 80)], 90),
        [
            EscapeEffect::Hint(0.25),
            EscapeEffect::Hint(0.75),
            EscapeEffect::Hint(1.0),
            EscapeEffect::Fire
        ]
    );
}

#[test]
fn sixty_three_points_or_a_slow_swipe_send_nothing() {
    assert_eq!(
        swipe(&PLAIN, &[(-16.0, 0), (-47.0, 60)], 70).last(),
        Some(&EscapeEffect::Clear)
    );
    assert_eq!(
        swipe(&PLAIN, &[(-100.0, 0)], 500).last(),
        Some(&EscapeEffect::Fire)
    );
    assert_eq!(
        swipe(&PLAIN, &[(-100.0, 0)], 501).last(),
        Some(&EscapeEffect::Clear)
    );
    assert_eq!(
        swipe(&PLAIN, &[(-100.0, 0), (-5.0, 501), (-5.0, 510)], 520),
        [
            EscapeEffect::Hint(1.0),
            EscapeEffect::Clear,
            EscapeEffect::Hold,
            EscapeEffect::Hold
        ]
    );
}

#[test]
fn dragging_back_cancels_but_a_finger_that_rolls_at_the_lift_does_not() {
    assert_eq!(
        swipe(&PLAIN, &[(-120.0, 0), (-20.0, 20), (10.0, 40)], 50),
        [
            EscapeEffect::Hint(1.0),
            EscapeEffect::Hint(1.0),
            EscapeEffect::Hold,
            EscapeEffect::Clear
        ]
    );
    assert_eq!(
        swipe(&PLAIN, &[(-120.0, 0), (2.0, 20), (2.0, 40)], 50).last(),
        Some(&EscapeEffect::Fire),
        "4 points are still a roll"
    );
    // Back, then left again: the swipe is on again.
    assert_eq!(
        swipe(&PLAIN, &[(-120.0, 0), (20.0, 20), (-8.0, 40)], 50).last(),
        Some(&EscapeEffect::Fire)
    );
}

#[test]
fn the_lifts_own_correction_counts_in_the_total_only() {
    // GPUI runs ahead of the finger and takes the difference back at the lift.
    let mut escape = EscapeSwipe::default();
    let _ = escape.step(&PLAIN, finger(Phase::Started, -90.0, 0));
    assert_eq!(
        escape.step(&PLAIN, finger(Phase::Ended, 12.0, 30)),
        EscapeEffect::Fire
    );
    let _ = escape.step(&PLAIN, finger(Phase::Started, -70.0, 100));
    assert_eq!(
        escape.step(&PLAIN, finger(Phase::Ended, 12.0, 130)),
        EscapeEffect::Clear
    );
}

#[test]
fn a_right_swipe_and_a_vertical_pan_pass_through() {
    for cx in [PLAIN, MOUSE] {
        assert_eq!(
            swipe(&cx, &[(20.0, 0), (-200.0, 20)], 30),
            [EscapeEffect::Pass; 3]
        );
        let mut escape = EscapeSwipe::default();
        let vertical = Step {
            dy: -40.0,
            ..finger(Phase::Started, 0.0, 0)
        };
        assert_eq!(escape.step(&cx, vertical), EscapeEffect::Pass);
        assert_eq!(
            escape.step(&cx, finger(Phase::Moved, -200.0, 10)),
            EscapeEffect::Pass
        );
        assert_eq!(
            escape.step(&cx, finger(Phase::Ended, 0.0, 20)),
            EscapeEffect::Pass
        );
    }
}

#[test]
fn a_swipe_that_is_not_straight_sends_nothing() {
    let slanted = |phase, dx, dy, at| Step {
        dy,
        ..finger(phase, dx, at)
    };
    let mut escape = EscapeSwipe::default();
    let _ = escape.step(&PLAIN, slanted(Phase::Started, -30.0, 0.0, 0));
    let _ = escape.step(&PLAIN, slanted(Phase::Moved, -50.0, 90.0, 20));
    assert_eq!(
        escape.step(&PLAIN, finger(Phase::Ended, 0.0, 40)),
        EscapeEffect::Clear
    );
    assert_eq!(
        escape.step(&PLAIN, slanted(Phase::Started, -80.0, 80.0, 100)),
        EscapeEffect::Pass
    );
}

#[test]
fn a_swipe_that_starts_at_a_window_edge_belongs_to_the_system() {
    let at = |start_x: f32, window_width: f32| {
        let cx = EscapeContext {
            start_x,
            window_width,
            ..PLAIN
        };
        swipe(&cx, &[(-100.0, 0)], 50)
    };
    for start_x in [0.0, 24.0, 1000.0, 1024.0, -5.0, 2000.0, f32::NAN] {
        assert_eq!(at(start_x, 1024.0), [EscapeEffect::Pass; 2], "{start_x}");
    }
    for start_x in [25.0, 999.0] {
        assert_eq!(
            at(start_x, 1024.0).last(),
            Some(&EscapeEffect::Fire),
            "{start_x}"
        );
    }
    for width in [0.0, -1.0, 40.0, f32::NAN, f32::INFINITY] {
        assert_eq!(at(30.0, width), [EscapeEffect::Pass; 2], "{width}");
    }
}

#[test]
fn a_cancelled_swipe_sends_nothing() {
    for cx in [PLAIN, MOUSE] {
        let mut escape = EscapeSwipe::default();
        let _ = escape.step(&cx, finger(Phase::Started, -100.0, 0));
        assert_eq!(
            escape.step(&cx, finger(Phase::Cancelled, 0.0, 20)),
            EscapeEffect::Clear
        );
        assert_eq!(
            escape.step(&cx, finger(Phase::Ended, -100.0, 30)),
            EscapeEffect::Pass
        );
    }
}

#[test]
fn a_trackpad_and_a_wheel_never_send_escape_or_disturb_a_finger() {
    let mut escape = EscapeSwipe::default();
    for source in [Source::Trackpad, Source::Wheel] {
        for phase in [Phase::Started, Phase::Moved, Phase::Ended] {
            let step = Step {
                source,
                ..finger(phase, -200.0, 0)
            };
            assert_eq!(escape.step(&PLAIN, step), EscapeEffect::Pass);
        }
    }
    let _ = escape.step(&PLAIN, finger(Phase::Started, -40.0, 0));
    for phase in [Phase::Started, Phase::Moved, Phase::Ended] {
        let step = Step {
            source: Source::Trackpad,
            ..finger(phase, 300.0, 10)
        };
        assert_eq!(escape.step(&PLAIN, step), EscapeEffect::Pass);
    }
    assert_eq!(
        escape.step(&PLAIN, finger(Phase::Ended, -40.0, 20)),
        EscapeEffect::Fire
    );
}

#[test]
fn the_coast_after_an_escape_reaches_nobody_until_the_next_touch() {
    let mut escape = EscapeSwipe::default();
    let _ = escape.step(&MOUSE, finger(Phase::Started, -80.0, 0));
    assert_eq!(
        escape.step(&MOUSE, finger(Phase::Ended, 0.0, 40)),
        EscapeEffect::Fire
    );
    for (phase, at) in [
        (Phase::Moved, 56),
        (Phase::Moved, 72),
        (Phase::Ended, 88),
        (Phase::Ended, 90),
    ] {
        assert_eq!(
            escape.step(&MOUSE, finger(phase, -60.0, at)),
            EscapeEffect::Hold
        );
    }
    assert_eq!(
        escape.step(&MOUSE, finger(Phase::Started, 20.0, 200)),
        EscapeEffect::Pass
    );
}

#[test]
fn a_program_that_reads_the_mouse_gets_a_slow_pan_whole() {
    assert_eq!(
        swipe(
            &MOUSE,
            &[
                (-10.0, 0),
                (-10.0, 60),
                (-10.0, 119),
                (-10.0, 120),
                (-10.0, 140)
            ],
            160
        ),
        [
            EscapeEffect::Hold,
            EscapeEffect::Hold,
            EscapeEffect::Hold,
            EscapeEffect::Flush(-40.0),
            EscapeEffect::Pass,
            EscapeEffect::Pass
        ]
    );
}

#[test]
fn a_program_that_reads_the_mouse_gets_what_was_held_when_the_swipe_fails() {
    // Too short.
    assert_eq!(
        swipe(&MOUSE, &[(-10.0, 0), (-30.0, 40)], 60),
        [
            EscapeEffect::Hold,
            EscapeEffect::Hold,
            EscapeEffect::Flush(-40.0)
        ]
    );
    // Turns to the right.
    assert_eq!(
        swipe(&MOUSE, &[(-30.0, 0), (10.0, 40), (10.0, 50)], 60),
        [
            EscapeEffect::Hold,
            EscapeEffect::Flush(-20.0),
            EscapeEffect::Pass,
            EscapeEffect::Pass
        ]
    );
    // Far enough at first, then held too long.
    assert_eq!(
        swipe(&MOUSE, &[(-70.0, 0), (-10.0, 200), (-10.0, 600)], 610),
        [
            EscapeEffect::Hint(1.0),
            EscapeEffect::Hint(1.0),
            EscapeEffect::Flush(-90.0),
            EscapeEffect::Pass
        ]
    );
}

#[test]
fn a_program_that_reads_the_mouse_still_gets_escape_from_a_flick() {
    assert_eq!(
        swipe(&MOUSE, &[(-20.0, 0), (-30.0, 30), (-30.0, 60)], 70),
        [
            EscapeEffect::Hold,
            EscapeEffect::Hold,
            EscapeEffect::Hint(1.0),
            EscapeEffect::Fire
        ]
    );
}

#[test]
fn what_the_program_reads_is_fixed_when_the_finger_goes_down() {
    let mut escape = EscapeSwipe::default();
    let _ = escape.step(&PLAIN, finger(Phase::Started, -20.0, 0));
    assert_eq!(
        escape.step(&MOUSE, finger(Phase::Moved, -10.0, 130)),
        EscapeEffect::Hint(30.0 / 64.0)
    );
}

#[test]
fn switched_off_nothing_changes_and_switching_off_midway_drops_the_swipe() {
    let off = EscapeContext {
        enabled: false,
        ..PLAIN
    };
    assert_eq!(swipe(&off, &[(-100.0, 0)], 50), [EscapeEffect::Pass; 2]);
    let mut escape = EscapeSwipe::default();
    let _ = escape.step(&PLAIN, finger(Phase::Started, -100.0, 0));
    assert_eq!(
        escape.step(&off, finger(Phase::Moved, -10.0, 10)),
        EscapeEffect::Clear
    );
    assert_eq!(
        escape.step(&PLAIN, finger(Phase::Ended, 0.0, 20)),
        EscapeEffect::Pass
    );
    let _ = escape.step(&PLAIN, finger(Phase::Started, -100.0, 100));
    escape.reset();
    assert_eq!(
        escape.step(&PLAIN, finger(Phase::Ended, 0.0, 120)),
        EscapeEffect::Pass
    );
}

#[test]
fn a_touch_that_stops_a_coast_can_still_swipe() {
    // GPUI starts such a touch with no movement, and the wheel needs that step.
    let mut escape = EscapeSwipe::default();
    assert_eq!(
        escape.step(&PLAIN, finger(Phase::Started, 0.0, 0)),
        EscapeEffect::Pass
    );
    assert_eq!(
        escape.step(&PLAIN, finger(Phase::Moved, -80.0, 30)),
        EscapeEffect::Hint(1.0)
    );
    assert_eq!(
        escape.step(&PLAIN, finger(Phase::Ended, 0.0, 40)),
        EscapeEffect::Fire
    );
    let _ = escape.step(&PLAIN, finger(Phase::Started, 0.0, 100));
    assert_eq!(
        escape.step(&PLAIN, finger(Phase::Ended, 0.0, 140)),
        EscapeEffect::Pass,
        "it only stopped the coast"
    );
}

#[test]
fn bad_numbers_and_a_clock_that_goes_back_never_send_escape() {
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::MIN] {
        let effects = swipe(&PLAIN, &[(bad, 0), (bad, 10)], 20);
        assert!(!effects.contains(&EscapeEffect::Fire), "{bad}");
        let effects = swipe(&MOUSE, &[(-10.0, 0), (bad, 10)], 20);
        assert_eq!(effects.last(), Some(&EscapeEffect::Flush(-10.0)), "{bad}");
    }
    assert_eq!(
        swipe(&PLAIN, &[(-100.0, 1_000)], 10).last(),
        Some(&EscapeEffect::Clear)
    );
}

#[test]
fn a_finger_that_shakes_on_the_way_back_still_cancels() {
    // Back by 20 points, then the lift rolls half a point to the left.
    assert_eq!(
        swipe(&PLAIN, &[(-120.0, 0), (20.0, 100), (-0.5, 120)], 125).last(),
        Some(&EscapeEffect::Clear)
    );
    // Back by 30 points in small steps with a shake between them.
    let mut moves = vec![(-120.0, 0)];
    for index in 1..11 {
        moves.push((3.0, index * 20));
        moves.push((-0.1, index * 20 + 10));
    }
    assert_eq!(
        swipe(&PLAIN, &moves, 230).last(),
        Some(&EscapeEffect::Clear)
    );
    // Going left with the same shake is still a swipe.
    let moves = moves.iter().map(|(dx, at)| (-dx.abs(), *at));
    assert_eq!(
        swipe(&PLAIN, &moves.collect::<Vec<_>>(), 230).last(),
        Some(&EscapeEffect::Fire)
    );
}

#[test]
fn a_reset_after_escape_does_not_let_the_coast_through() {
    // The caller resets for a popup, which Esc itself may open or close.
    let mut escape = EscapeSwipe::default();
    let _ = escape.step(&MOUSE, finger(Phase::Started, -80.0, 0));
    assert_eq!(
        escape.step(&MOUSE, finger(Phase::Ended, 0.0, 40)),
        EscapeEffect::Fire
    );
    escape.reset();
    assert_eq!(
        escape.step(&MOUSE, finger(Phase::Moved, -60.0, 56)),
        EscapeEffect::Hold
    );
    assert_eq!(
        escape.step(&MOUSE, finger(Phase::Started, -80.0, 200)),
        EscapeEffect::Hint(1.0),
        "the next swipe is its own"
    );
}

#[test]
fn a_full_hint_always_means_that_a_lift_sends_escape() {
    let slanted = Step {
        dy: 90.0,
        ..finger(Phase::Moved, -50.0, 20)
    };
    let mut escape = EscapeSwipe::default();
    let _ = escape.step(&PLAIN, finger(Phase::Started, -30.0, 0));
    assert_eq!(escape.step(&PLAIN, slanted), EscapeEffect::Hold);
}
