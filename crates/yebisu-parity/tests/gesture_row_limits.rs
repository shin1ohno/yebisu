//! The exact limits of a finger's row swipe.
use yebisu_parity::gesture::{
    ActionSpec, LayoutDirection::LeftToRight, Millis, Phase, RowActions, RowEffect, RowSwipe, Side,
    Source, Step,
};

type Swipe = RowSwipe<usize, &'static str>;
type Effect = RowEffect<usize, &'static str>;

fn button(id: &'static str, full_swipe: bool) -> ActionSpec<&'static str> {
    ActionSpec {
        id,
        width: 96.0,
        destructive: false,
        full_swipe,
    }
}

fn step(phase: Phase, dx: f32, dy: f32, at: u64) -> Step {
    Step {
        phase,
        dx,
        dy,
        at: Millis(at),
        source: Source::Finger,
    }
}

/// A finger's `moves` (dx, ms) over row 0, then a lift at `lift` ms.
fn swipe(actions: &RowActions<&'static str>, moves: &[(f32, u64)], lift: u64) -> (Swipe, Effect) {
    let mut swipe = Swipe::default();
    for (index, (dx, at)) in moves.iter().enumerate() {
        let phase = if index == 0 {
            Phase::Started
        } else {
            Phase::Moved
        };
        let _ = swipe.step(&0, actions, 300.0, LeftToRight, step(phase, *dx, 0.0, *at));
    }
    let last = step(Phase::Ended, 0.0, 0.0, lift);
    let effect = swipe.step(&0, actions, 300.0, LeftToRight, last);
    (swipe, effect)
}

/// True when the swipe opens a row whose trailing button is 96 points wide.
fn opens(moves: &[(f32, u64)], lift: u64) -> bool {
    let actions = RowActions {
        leading: Vec::new(),
        trailing: vec![button("esc", false)],
    };
    swipe(&actions, moves, lift).0.is_open(&0)
}

#[test]
fn a_flick_counts_from_one_frame_of_a_fast_screen_to_100_ms() {
    assert!(opens(&[(-9.0, 0), (-10.0, 8)], 10), "8 ms apart");
    assert!(!opens(&[(-9.0, 0), (-10.0, 7)], 10), "7 ms say nothing");
    assert!(opens(&[(-9.0, 0), (-20.0, 40)], 45), "40 ms apart");
    assert!(!opens(&[(-9.0, 0), (-20.0, 41)], 45), "it had stopped");
    let still = [(0.0, 50), (0.0, 90)];
    let flick = |end| {
        let moves = [&[(-9.0, 0), (-33.0, 10)], &still[..], &[(0.0, end)]].concat();
        opens(&moves, end)
    };
    assert!(flick(100), "33 points in the last 100 ms");
    assert!(!flick(101), "the fast part is too long ago");
}

#[test]
fn a_flick_counts_until_40_ms_after_the_last_movement() {
    let moves = [(-9.0, 0), (-10.0, 10), (-10.0, 20)];
    assert!(opens(&moves, 60));
    assert!(!opens(&moves, 61));
}

#[test]
fn a_flick_back_must_also_be_faster_than_300_points_a_second() {
    let back = |dx: f32| opens(&[(-70.0, 0), (dx, 10), (dx, 20)], 25);
    assert!(back(3.0), "300 is not over it");
    assert!(!back(3.5));
}

#[test]
fn a_swipe_that_starts_with_less_than_the_slop_on_its_axis_counts_at_once() {
    // GPUI measures the slop on the diagonal, then drops the other axis.
    let actions = RowActions {
        leading: Vec::new(),
        trailing: vec![button("esc", false)],
    };
    for (dx, dy) in [(0.0, 6.0), (6.0, 0.0)] {
        let (mut swipe, effect) = swipe(&actions, &[(-90.0, 0)], 100);
        assert!(matches!(effect, RowEffect::Opened { .. }));
        let first = step(Phase::Started, dx, dy, 1_000);
        assert_eq!(
            swipe.step(&1, &actions, 300.0, LeftToRight, first),
            RowEffect::Closed { row: 0 }
        );
    }
}

#[test]
fn a_full_swipe_runs_only_an_action_that_allows_it() {
    let lift = |leading| {
        let actions = RowActions {
            leading,
            trailing: Vec::new(),
        };
        swipe(&actions, &[(290.0, 0)], 100).1
    };
    assert_eq!(
        lift(vec![button("pin", false)]),
        RowEffect::Opened {
            row: 0,
            side: Side::Leading
        }
    );
    assert_eq!(
        lift(vec![button("pin", false), button("read", true)]),
        RowEffect::Commit {
            row: 0,
            action: "read"
        }
    );
}

#[test]
fn at_most_eight_rows_slide_at_once() {
    let actions = RowActions {
        leading: Vec::new(),
        trailing: vec![button("esc", false)],
    };
    let mut swipe = Swipe::default();
    for row in 0..20 {
        for (phase, dx) in [(Phase::Started, -90.0), (Phase::Ended, 0.0)] {
            let _ = swipe.step(&row, &actions, 300.0, LeftToRight, step(phase, dx, 0.0, 50));
        }
    }
    let sliding = (0..20).filter(|row| swipe.offset(row, Millis(50)) != 0.0);
    assert_eq!(sliding.collect::<Vec<_>>(), (12..20).collect::<Vec<_>>());
}
