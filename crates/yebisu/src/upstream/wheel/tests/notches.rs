// Modified from shin1ohno/herdr-gpui crates/sheprd-gpui/src/terminal/tests/wheel_notches.rs at 398c132a06723a0cc1494842a34666d173ec0200
use super::*;

fn hit(target: InputTarget) -> WheelTarget {
    WheelTarget {
        target,
        mouse_reporting: false,
        stepwise: false,
        bounds: Bounds::default(),
        position: ClientMousePosition::Cell { column: 2, row: 3 },
        geometry: None,
    }
}

fn notch(count: f32) -> ScrollEvent {
    ScrollEvent {
        delta: ScrollDelta::Lines(point(0., count * f32::from(PLATFORM_NOTCH_LINES))),
        touch_phase: TouchPhase::Moved,
        ..Default::default()
    }
}

/// Smooth scrolling reads `wheel_rows` and the whole-line path reads
/// `steps`; a notch must scroll Herdr's `mouse_scroll_lines` on both.
#[test]
fn wheel_notches_scroll_the_configured_lines_and_pixels_do_not() {
    let pane = hit(InputTarget::Pane("pane".into()));
    for lines in [1, 3, 5, 7] {
        let count = NonZeroU16::new(lines).unwrap_or_else(|| panic!("count"));
        let mut wheel = WheelAccumulator::default();
        let expected = lines as i16;
        assert_eq!(wheel_rows(&notch(1.), CELL_HEIGHT, count), f32::from(lines));
        assert_eq!(
            wheel
                .steps(&pane, &notch(1.), 10., CELL_HEIGHT, count)
                .lines,
            expected
        );
        assert_eq!(
            wheel
                .steps(&pane, &notch(-2.), 10., CELL_HEIGHT, count)
                .lines,
            -2 * expected
        );
    }
    // Half a notch at five lines keeps its remainder for the next half.
    let mut wheel = WheelAccumulator::default();
    let five = NonZeroU16::new(5).unwrap_or_else(|| panic!("count"));
    assert_eq!(
        wheel
            .steps(&pane, &notch(0.5), 10., CELL_HEIGHT, five)
            .lines,
        2
    );
    assert_eq!(
        wheel
            .steps(&pane, &notch(0.5), 10., CELL_HEIGHT, five)
            .lines,
        3
    );
    // Large counts stay within the per-event bound.
    let huge = NonZeroU16::new(u16::MAX).unwrap_or_else(|| panic!("count"));
    assert_eq!(
        wheel.steps(&pane, &notch(1.), 10., CELL_HEIGHT, huge).lines,
        128
    );
    // Trackpad pixels map one cell height to one row whatever the count.
    let pixels = ScrollEvent {
        delta: ScrollDelta::Pixels(point(px(0.), px(CELL_HEIGHT * 2.))),
        touch_phase: TouchPhase::Started,
        ..Default::default()
    };
    assert_eq!(wheel_rows(&pixels, CELL_HEIGHT, five), 2.);
    let mut wheel = WheelAccumulator::default();
    assert_eq!(wheel.steps(&pane, &pixels, 10., CELL_HEIGHT, five).lines, 2);
}

/// A notch's columns are not scaled: Herdr's count is for vertical lines.
#[test]
fn horizontal_notches_ignore_mouse_scroll_lines() {
    let mut pane = hit(InputTarget::Pane("pane".into()));
    pane.mouse_reporting = true;
    let event = ScrollEvent {
        delta: ScrollDelta::Lines(point(1., 0.)),
        touch_phase: TouchPhase::Moved,
        ..Default::default()
    };
    let five = NonZeroU16::new(5).unwrap_or_else(|| panic!("count"));
    let mut wheel = WheelAccumulator::default();
    assert_eq!(
        wheel.steps(&pane, &event, 10., CELL_HEIGHT, five),
        WheelSteps {
            lines: 0,
            columns: 1
        }
    );
}

/// herdr-app #142: a slow click of the wheel is one notch, and a program that
/// reads the mouse hears all of it: three reports, not one and not none.
#[test]
fn issue_142_one_slow_notch_is_three_reports_for_a_program_reading_the_mouse() {
    let mut pane = hit(InputTarget::Pane("pane".into()));
    pane.mouse_reporting = true;
    pane.stepwise = true;
    let mut wheel = WheelAccumulator::default();
    for (count, expected) in [
        (1., ClientMouseKind::ScrollUp),
        (-1., ClientMouseKind::ScrollDown),
    ] {
        let steps = wheel.steps(
            &pane,
            &notch(count),
            10.,
            CELL_HEIGHT,
            DEFAULT_MOUSE_SCROLL_LINES,
        );
        let events = pane
            .wheel_events(steps, Modifiers::default())
            .map(|event| match event {
                ClientPaneInputEvent::Mouse { kind, lines, .. } => (kind, lines),
                event => panic!("unexpected wheel event {event:?}"),
            })
            .collect::<Vec<_>>();
        assert_eq!(events, [(expected, 1); 3]);
    }
}
