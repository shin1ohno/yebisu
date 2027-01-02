//! Raw points through the recognizer into the reducers, as in the browser,
//! and long streams of nonsense.
use yebisu_parity::gesture::{
    ActionSpec, EscapeContext, EscapeEffect, EscapeSwipe, LayoutDirection, Millis, PageSwipe,
    PageTurn, Phase, Recognized, Recognizer, RowActions, RowEffect, RowSwipe, Side, Source, Step,
};

/// The steps of one finger that visits `points` (x, y, ms) and lifts at the
/// last one, while a second finger rests nearby.
fn pan(points: &[(f32, f32, u64)]) -> Vec<Step> {
    let mut recognizer = Recognizer::default();
    let last = points.len().saturating_sub(1);
    let mut steps = Vec::new();
    for (index, &(x, y, at)) in points.iter().enumerate() {
        let phase = match index {
            0 => Phase::Started,
            _ if index == last => Phase::Ended,
            _ => Phase::Moved,
        };
        for recognized in [
            recognizer.pointer(1, phase, x, y, Millis(at)),
            recognizer.pointer(2, phase, 900.0 - x, y, Millis(at)),
        ] {
            if let Recognized::Step(step) = recognized {
                steps.push(step);
            }
        }
    }
    steps
}

#[test]
fn one_quick_pan_to_the_left_is_an_escape_a_page_turn_and_an_open_row() {
    let steps = pan(&[
        (500.0, 300.0, 0),
        (470.0, 303.0, 16),
        (430.0, 310.0, 32),
        (400.0, 318.0, 48),
        (400.0, 318.0, 56),
    ]);
    assert_eq!(steps.len(), 4);
    let cx = EscapeContext {
        enabled: true,
        reads_mouse: false,
        start_x: 500.0,
        window_width: 1024.0,
    };
    let actions = RowActions {
        leading: Vec::new(),
        trailing: vec![ActionSpec {
            id: "esc",
            width: 80.0,
            destructive: false,
            full_swipe: false,
        }],
    };
    let dir = LayoutDirection::LeftToRight;
    let (mut escape, mut pages) = (EscapeSwipe::default(), PageSwipe::default());
    let mut rows = RowSwipe::<u8, &str>::default();
    let mut last = None;
    for step in steps {
        last = Some((
            escape.step(&cx, step),
            pages.step(2, dir, step),
            rows.step(&7, &actions, 300.0, dir, step),
        ));
    }
    assert_eq!(
        last,
        Some((
            EscapeEffect::Fire,
            Some(PageTurn::Next),
            RowEffect::Opened {
                row: 7,
                side: Side::Trailing
            }
        ))
    );
}

/// A fixed stream of numbers that look random.
struct Noise(u64);

impl Noise {
    fn next(&mut self, below: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(self.0 >> 33).unwrap_or(0) % below
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.next(from.len())]
    }
}

#[test]
fn any_stream_of_steps_keeps_rows_in_bounds_and_loses_nothing() {
    let deltas = [
        0.0,
        -3.0,
        5.0,
        -40.0,
        90.0,
        -400.0,
        700.0,
        f32::NAN,
        f32::INFINITY,
        f32::MIN,
    ];
    let phases = [
        Phase::Started,
        Phase::Moved,
        Phase::Moved,
        Phase::Ended,
        Phase::Cancelled,
    ];
    let sources = [
        Source::Finger,
        Source::Finger,
        Source::Trackpad,
        Source::Wheel,
    ];
    let widths = [300.0, 300.0, 120.0, 0.0, -1.0, f32::NAN];
    let action = |id, destructive| ActionSpec {
        id,
        width: 90.0,
        destructive,
        full_swipe: true,
    };
    let actions = RowActions {
        leading: vec![action("pin", false)],
        trailing: vec![action("close", true)],
    };
    let cx = EscapeContext {
        enabled: true,
        reads_mouse: true,
        start_x: 200.0,
        window_width: 800.0,
    };
    let mut noise = Noise(20_261_224);
    let mut rows = RowSwipe::<usize, &str>::default();
    let (mut escape, mut pages) = (EscapeSwipe::default(), PageSwipe::default());
    let (mut commits, mut opened, mut fired, mut turned) = (0, 0, 0, 0);
    let mut at = 1_000_000;
    for _ in 0..50_000 {
        // Now and then the clock goes back.
        at = if noise.next(500) == 0 {
            at - 900
        } else {
            at + u64::try_from(noise.next(60)).unwrap_or(0)
        };
        let step = Step {
            phase: noise.pick(&phases),
            dx: noise.pick(&deltas),
            dy: noise.pick(&[0.0, 0.0, 0.0, 9.0, f32::NAN]),
            at: Millis(at),
            source: noise.pick(&sources),
        };
        let dir = noise.pick(&[LayoutDirection::LeftToRight, LayoutDirection::RightToLeft]);
        let row = noise.next(4);
        match rows.step(&row, &actions, noise.pick(&widths), dir, step) {
            RowEffect::Commit { action, .. } => {
                assert_eq!(action, "pin");
                assert_eq!((step.phase, step.source), (Phase::Ended, Source::Finger));
                commits += 1;
            }
            RowEffect::Opened { row, .. } => {
                assert!(rows.is_open(&row));
                opened += 1;
            }
            RowEffect::Closed { row } => assert!(!rows.is_open(&row)),
            RowEffect::Redraw | RowEffect::None => {}
        }
        for row in 0..4 {
            let offset = rows.offset(&row, Millis(at));
            assert!(offset.abs() <= 300.0, "row {row} at {offset}");
        }
        match escape.step(&cx, step) {
            EscapeEffect::Fire => {
                assert_eq!((step.phase, step.source), (Phase::Ended, Source::Finger));
                fired += 1;
            }
            EscapeEffect::Flush(dx) => assert!(dx.is_finite()),
            EscapeEffect::Hint(part) => assert!((0.0..=1.0).contains(&part)),
            EscapeEffect::Pass | EscapeEffect::Hold | EscapeEffect::Clear => {}
        }
        turned += usize::from(pages.step(3, dir, step).is_some());
        if noise.next(200) == 0 {
            let gone = noise.next(4);
            let _ = rows.retain(|row| *row != gone);
            assert_eq!(rows.offset(&gone, Millis(at)), 0.0);
        }
    }
    assert!(commits > 0 && opened > 0 && fired > 0 && turned > 0);
}
