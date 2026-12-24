//! A touch that catches a coast. GPUI starts it with no movement and skips the
//! slop, so its first real steps are the point or two that a finger rolls.
use yebisu_parity::gesture::{
    ActionSpec, EscapeContext, EscapeEffect, EscapeSwipe, LayoutDirection::LeftToRight, Millis,
    Phase, RowActions, RowEffect, RowSwipe, Side, Source, Step,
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

/// A touch that catches a coast at 0 ms, makes `moves` and lifts at `lift` ms.
fn caught(moves: &[(f32, u64)], lift: u64) -> Vec<Step> {
    let mut steps = vec![finger(Phase::Started, 0.0, 0)];
    steps.extend(moves.iter().map(|(dx, at)| finger(Phase::Moved, *dx, *at)));
    steps.push(finger(Phase::Ended, 0.0, lift));
    steps
}

fn escape(cx: &EscapeContext, moves: &[(f32, u64)], lift: u64) -> Vec<EscapeEffect> {
    let mut escape = EscapeSwipe::default();
    caught(moves, lift)
        .into_iter()
        .map(|step| escape.step(cx, step))
        .collect()
}

#[test]
fn a_finger_that_rolls_first_still_opens_the_side_it_swipes_to() {
    let button = |id| ActionSpec {
        id,
        width: 80.0,
        destructive: false,
        full_swipe: false,
    };
    let actions = RowActions {
        leading: vec![button("pin")],
        trailing: vec![button("esc")],
    };
    for (roll, side) in [(1.0, Side::Trailing), (-1.0, Side::Leading)] {
        let mut rows = RowSwipe::<u8, &str>::default();
        let effects: Vec<_> = caught(&[(roll, 8), (roll * -30.0, 16), (roll * -40.0, 60)], 200)
            .into_iter()
            .map(|step| rows.step(&7, &actions, 300.0, LeftToRight, step))
            .collect();
        assert_eq!(effects.last(), Some(&RowEffect::Opened { row: 7, side }));
    }
}

#[test]
fn a_roll_of_a_few_points_does_not_close_the_open_row() {
    let actions = RowActions {
        leading: Vec::new(),
        trailing: vec![ActionSpec {
            id: "esc",
            width: 80.0,
            destructive: false,
            full_swipe: false,
        }],
    };
    let mut rows = RowSwipe::<u8, &str>::default();
    for (phase, dx, at) in [(Phase::Started, -70.0, 0), (Phase::Ended, 0.0, 100)] {
        let _ = rows.step(&1, &actions, 300.0, LeftToRight, finger(phase, dx, at));
    }
    for step in caught(&[(2.0, 1_010), (-3.0, 1_020)], 1_040) {
        assert_eq!(
            rows.step(&2, &actions, 300.0, LeftToRight, step),
            RowEffect::None
        );
    }
    assert!(rows.is_open(&1), "the finger only stopped the list");
}

#[test]
fn a_finger_that_rolls_right_first_still_sends_escape() {
    for cx in [PLAIN, MOUSE] {
        let effects = escape(&cx, &[(1.0, 8), (-40.0, 16), (-40.0, 40)], 60);
        assert_eq!(effects.last(), Some(&EscapeEffect::Fire));
    }
}

#[test]
fn time_at_rest_before_the_swipe_does_not_count() {
    // The finger holds the text still for a second, then swipes.
    for cx in [PLAIN, MOUSE] {
        let effects = escape(&cx, &[(-1.0, 40), (-40.0, 1_000), (-40.0, 1_040)], 1_060);
        assert_eq!(effects.last(), Some(&EscapeEffect::Fire));
        let effects = escape(&cx, &[(-40.0, 1_000), (-40.0, 1_040)], 1_501);
        assert_ne!(
            effects.last(),
            Some(&EscapeEffect::Fire),
            "501 ms is still too slow"
        );
    }
}

#[test]
fn a_program_that_reads_the_mouse_gets_the_roll_too() {
    use EscapeEffect::{Flush, Hold, Pass};
    assert_eq!(
        escape(&MOUSE, &[(-3.0, 10), (12.0, 20), (5.0, 30)], 40),
        [Pass, Hold, Flush(9.0), Pass, Pass],
        "to the right"
    );
    assert_eq!(
        escape(&MOUSE, &[(-3.0, 10), (-2.0, 20)], 40),
        [Pass, Hold, Hold, Flush(-5.0)],
        "never clear"
    );
    assert_eq!(
        escape(&MOUSE, &[(-3.0, 10), (3.0, 20)], 40),
        [Pass, Hold, Hold, Pass],
        "back where it was, so nothing is owed"
    );
}

#[test]
fn a_program_that_does_not_read_the_mouse_never_waits_for_a_roll() {
    use EscapeEffect::Pass;
    assert_eq!(
        escape(&PLAIN, &[(-3.0, 10), (15.0, 20), (5.0, 30)], 40),
        [Pass; 5]
    );
    assert_eq!(escape(&PLAIN, &[(-3.0, 10), (-2.0, 20)], 40), [Pass; 4]);
}

#[test]
fn a_roll_is_forgotten_when_the_terminal_or_the_system_takes_the_touch_away() {
    use EscapeEffect::{Hold, Pass};
    let off = EscapeContext {
        enabled: false,
        ..MOUSE
    };
    for (cx, phase) in [(off, Phase::Moved), (MOUSE, Phase::Cancelled)] {
        let mut escape = EscapeSwipe::default();
        let _ = escape.step(&MOUSE, finger(Phase::Started, 0.0, 0));
        assert_eq!(
            escape.step(&MOUSE, finger(Phase::Moved, -3.0, 10)),
            Hold,
            "{phase:?}"
        );
        assert_eq!(escape.step(&cx, finger(phase, 0.0, 20)), Pass);
        assert_eq!(
            escape.step(&MOUSE, finger(Phase::Moved, -90.0, 30)),
            Pass,
            "{phase:?}: it does not become a swipe later"
        );
        assert_eq!(escape.step(&MOUSE, finger(Phase::Ended, 0.0, 40)), Pass);
    }
}
