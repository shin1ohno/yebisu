//! A finger that rests on the terminal makes no steps, so the time comes in
//! by itself; and what a program that reads the mouse gets of a pan.
use yebisu_parity::gesture::{
    EscapeContext,
    EscapeEffect::{self, Clear, Fire, Flush, Hint, Hold, Pass},
    EscapeSwipe, Millis, Phase, Source, Step,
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

/// A swipe over `cx` whose first step moves by `dx` at 1000 ms.
fn begun(cx: &EscapeContext, dx: f32) -> EscapeSwipe {
    let mut escape = EscapeSwipe::default();
    let _ = escape.step(cx, finger(Phase::Started, dx, 1_000));
    escape
}

#[test]
fn the_hint_goes_when_a_lift_no_longer_sends_escape() {
    let mut escape = begun(&PLAIN, -80.0);
    assert_eq!(escape.deadline(), Some(Millis(1_501)));
    assert_eq!(escape.tick(Millis(1_500)), None);
    assert_eq!(escape.tick(Millis(1_501)), Some(Clear));
    assert_eq!(escape.tick(Millis(1_502)), None, "once");
    assert_eq!(escape.deadline(), None);
    assert_eq!(
        escape.step(&PLAIN, finger(Phase::Ended, 0.0, 1_600)),
        Hold,
        "and the lift sends nothing"
    );
    let mut escape = begun(&PLAIN, -80.0);
    let _ = escape.tick(Millis(1_500));
    assert_eq!(
        escape.step(&PLAIN, finger(Phase::Ended, 0.0, 1_500)),
        Fire,
        "a tick in time changes nothing"
    );
}

#[test]
fn a_program_that_reads_the_mouse_does_not_wait_for_a_finger_at_rest() {
    let mut escape = begun(&MOUSE, -10.0);
    let _ = escape.step(&MOUSE, finger(Phase::Moved, -20.0, 1_050));
    assert_eq!(escape.deadline(), Some(Millis(1_120)));
    assert_eq!(escape.tick(Millis(1_119)), None);
    assert_eq!(escape.tick(Millis(1_120)), Some(Flush(-30.0)));
    assert_eq!(escape.tick(Millis(1_140)), None, "not twice");
    assert_eq!(
        escape.step(&MOUSE, finger(Phase::Moved, -80.0, 1_150)),
        Pass
    );
    assert_eq!(escape.step(&MOUSE, finger(Phase::Ended, 0.0, 1_160)), Pass);
}

#[test]
fn a_swipe_that_is_far_enough_may_still_become_escape_after_120_ms() {
    let mut escape = begun(&MOUSE, -70.0);
    assert_eq!(escape.tick(Millis(1_120)), None);
    assert_eq!(escape.deadline(), Some(Millis(1_501)));
    assert_eq!(escape.tick(Millis(1_501)), Some(Flush(-70.0)));
}

#[test]
fn there_is_nothing_to_wait_for_without_a_swipe_to_the_left() {
    for cx in [PLAIN, MOUSE] {
        for dx in [0.0, 5.0, 60.0, f32::NAN] {
            let mut escape = begun(&cx, dx);
            assert_eq!(escape.deadline(), None, "{dx}");
            assert_eq!(escape.tick(Millis(9_000)), None, "{dx}");
        }
        let mut escape = begun(&cx, -80.0);
        escape.reset();
        assert_eq!(escape.deadline(), None);
        assert_eq!(escape.tick(Millis(9_000)), None);
    }
    assert_eq!(EscapeSwipe::default().tick(Millis(0)), None);
}

#[test]
fn a_clock_that_goes_back_or_ends_does_not_keep_the_swipe() {
    assert_eq!(begun(&PLAIN, -80.0).tick(Millis(5)), Some(Clear));
    assert_eq!(begun(&MOUSE, -30.0).tick(Millis(5)), Some(Flush(-30.0)));
    let mut escape = EscapeSwipe::default();
    let last = finger(Phase::Started, -80.0, u64::MAX);
    assert_eq!(escape.step(&PLAIN, last), Hint(1.0));
    assert_eq!(escape.deadline(), Some(Millis(u64::MAX)));
}

/// Numbers that look random, below `below`.
fn noise(seed: &mut u64, below: usize) -> usize {
    *seed = seed
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    usize::try_from(*seed >> 33).unwrap_or(0) % below
}

#[test]
fn a_program_that_reads_the_mouse_gets_all_of_a_pan_or_an_escape() {
    // Whole points, so that sums are exact.
    let deltas = [0.0, -1.0, 2.0, -3.0, -8.0, -20.0, -40.0, 5.0, 30.0];
    let mut seed = 20_261_224;
    let (mut fired, mut whole) = (0, 0);
    for _ in 0..20_000 {
        let mut escape = EscapeSwipe::default();
        let (mut at, mut moved, mut got) = (0, 0.0, 0.0);
        let mut ended = None;
        for index in 0..=noise(&mut seed, 12) + 1 {
            let phase = if index == 0 {
                Phase::Started
            } else {
                Phase::Moved
            };
            let mut effects: Vec<(f32, EscapeEffect)> = Vec::new();
            let dx = deltas[noise(&mut seed, deltas.len())];
            effects.push((dx, escape.step(&MOUSE, finger(phase, dx, at))));
            at += u64::try_from(noise(&mut seed, 70)).unwrap_or(0);
            effects.extend(escape.tick(Millis(at)).map(|effect| (0.0, effect)));
            moved += dx;
            for (dx, effect) in effects {
                match effect {
                    Pass => got += dx,
                    Flush(held) => got += held,
                    Hold | Hint(_) => {}
                    // Only a lift may end a swipe here.
                    Fire | Clear => got = f32::NAN,
                }
            }
        }
        match escape.step(&MOUSE, finger(Phase::Ended, -2.0, at)) {
            Pass => got -= 2.0,
            Flush(held) => got += held,
            effect => ended = Some(effect),
        }
        match ended {
            None => {
                assert_eq!(got, moved - 2.0, "nothing is lost or sent twice");
                whole += 1;
            }
            Some(effect) => {
                assert_eq!(effect, Fire);
                assert_eq!(got, 0.0, "an escape scrolls nothing");
                fired += 1;
            }
        }
    }
    assert!(fired > 100 && whole > 100);
}
