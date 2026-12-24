//! What the view of a list may rely on, whatever comes in: the effects tell
//! which row is open, nothing moves without an effect, and no row jumps.
use yebisu_parity::gesture::{
    ActionSpec, LayoutDirection, Millis, Phase, RowActions, RowEffect, RowSwipe, Source, Step,
};

/// Numbers that look random, below `below`.
fn noise(seed: &mut u64, below: usize) -> usize {
    *seed = seed
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    usize::try_from(*seed >> 33).unwrap_or(0) % below
}

fn actions() -> RowActions<&'static str> {
    let button = |id, destructive| ActionSpec {
        id,
        width: 80.0,
        destructive,
        full_swipe: true,
    };
    RowActions {
        leading: vec![button("pin", false)],
        trailing: vec![button("esc", false), button("close", true)],
    }
}

/// Runs `check` over many steps of `sources`, with each row's offset just
/// before and after.
fn stream(
    seed: u64,
    sources: [Source; 2],
    mut check: impl FnMut(&RowSwipe<usize, &str>, Step, &RowEffect<usize, &str>, [(f32, f32); 3]),
) {
    let deltas = [
        0.0, -3.0, 5.0, -12.0, 30.0, -40.0, 90.0, -90.0, -200.0, 200.0,
    ];
    let phases = [
        Phase::Started,
        Phase::Moved,
        Phase::Moved,
        Phase::Moved,
        Phase::Ended,
        Phase::Ended,
        Phase::Cancelled,
    ];
    let mut seed = seed;
    let mut swipe = RowSwipe::<usize, &str>::default();
    let mut at = 0;
    for _ in 0..60_000 {
        at += u64::try_from(noise(&mut seed, 60)).unwrap_or(0);
        let step = Step {
            phase: phases[noise(&mut seed, phases.len())],
            dx: deltas[noise(&mut seed, deltas.len())],
            dy: [0.0, 0.0, 0.0, 0.0, 14.0][noise(&mut seed, 5)],
            at: Millis(at),
            source: sources[noise(&mut seed, 2)],
        };
        let row = noise(&mut seed, 3);
        let before = [0, 1, 2].map(|row| swipe.offset(&row, step.at));
        let effect = swipe.step(&row, &actions(), 300.0, LayoutDirection::LeftToRight, step);
        let after = [0, 1, 2].map(|row| swipe.offset(&row, step.at));
        let moved = [0, 1, 2].map(|row: usize| (before[row], after[row]));
        check(&swipe, step, &effect, moved);
    }
}

#[test]
fn the_effects_alone_tell_which_row_is_open() {
    let mut open = None;
    stream(
        1,
        [Source::Finger, Source::Trackpad],
        |swipe, step, effect, _| {
            match effect {
                RowEffect::Opened { row, side } => open = Some((*row, *side)),
                RowEffect::Closed { row } => {
                    assert_eq!(open.map(|(open, _)| open), Some(*row), "{step:?}");
                    open = None;
                }
                RowEffect::Commit { .. } => open = None,
                RowEffect::Redraw | RowEffect::None => {}
            }
            let shown = swipe.open_row().map(|(row, side)| (*row, side));
            assert_eq!(shown, open, "{step:?} {effect:?}");
        },
    );
}

#[test]
fn nothing_moves_without_an_effect() {
    let mut moving = false;
    stream(
        2,
        [Source::Finger, Source::Trackpad],
        |swipe, step, effect, rows| {
            if *effect == RowEffect::None {
                for (before, after) in rows {
                    assert_eq!(before, after, "{step:?}");
                }
            }
            let now = swipe.is_moving(step.at);
            assert!(
                moving || !now || *effect != RowEffect::None,
                "a slide began in silence: {step:?}"
            );
            moving = now;
        },
    );
}

#[test]
fn only_the_finger_moves_a_row_at_once() {
    for source in [Source::Finger, Source::Trackpad] {
        // How far the gesture has gone since its first step.
        let mut path = 0.0_f32;
        stream(3, [source; 2], |_, step, effect, rows| {
            path = if step.phase == Phase::Started {
                step.dx.abs()
            } else {
                path + step.dx.abs()
            };
            let jumped = rows
                .iter()
                .filter(|(before, after)| before != after)
                .count();
            assert!(jumped <= 1, "{step:?} {effect:?} {rows:?}");
            for (before, after) in rows {
                assert!(
                    (before - after).abs() <= path + 0.01,
                    "{step:?} {effect:?} {rows:?}"
                );
            }
        });
    }
}
