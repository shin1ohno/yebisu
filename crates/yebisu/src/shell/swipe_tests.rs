use super::{
    Clock, coast_stop, step_from,
    touch::{drag, flick, frames, tap},
};
use gpui::{
    Context, IntoElement, Modifiers, Pixels, Point, Render, ScrollDelta, ScrollEvent, ScrollSource,
    TestAppContext, TouchPhase, VisualTestContext, Window, div, point, prelude::*, px, size,
};
use yebisu_parity::gesture::{Millis, Phase, Recognized, Recognizer, Source, Step};

fn event(delta: ScrollDelta, touch_phase: TouchPhase, source: ScrollSource) -> ScrollEvent {
    ScrollEvent {
        position: Point::default(),
        delta,
        modifiers: Modifiers::none(),
        touch_phase,
        source,
    }
}

#[test]
fn a_scroll_event_keeps_its_phase_its_movement_and_its_source() {
    let pixels = ScrollDelta::Pixels(point(px(-12.), px(3.)));
    let lines = ScrollDelta::Lines(point(-2., 1.));
    let at = Millis(41);
    for (delta, source, dx, dy, expected) in [
        (pixels, ScrollSource::Touch, -12., 3., Source::Finger),
        (pixels, ScrollSource::Pointer, -12., 3., Source::Trackpad),
        (lines, ScrollSource::Pointer, -2., 1., Source::Wheel),
    ] {
        for (phase, expected_phase) in [
            (TouchPhase::Started, Phase::Started),
            (TouchPhase::Moved, Phase::Moved),
            (TouchPhase::Ended, Phase::Ended),
            (TouchPhase::Cancelled, Phase::Cancelled),
        ] {
            assert_eq!(
                step_from(&event(delta, phase, source), at),
                Step {
                    phase: expected_phase,
                    dx,
                    dy,
                    at,
                    source: expected,
                }
            );
        }
    }
}

#[test]
fn the_clock_never_goes_back_and_a_test_can_set_it() {
    let mut clock = Clock::default();
    let first = clock.now();
    assert!(clock.now() >= first);
    clock.set = Some(Millis(5_000));
    assert_eq!(clock.now(), Millis(5_000));
}

/// A button on a layer; `stop` puts a coast stop under it.
struct Surface {
    stop: bool,
    taps: usize,
    steps: Vec<Step>,
}

impl Render for Surface {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let layer = if self.stop {
            coast_stop("layer")
        } else {
            div().id("layer").absolute().inset_0()
        };
        div()
            .relative()
            .size_full()
            .child(layer.on_scroll(cx.listener(|this, event, _, _| {
                this.steps.push(step_from(event, Millis(0)));
            })))
            .child(
                div()
                    .id("button")
                    .size(px(300.))
                    .on_click(cx.listener(|this, _, _, _| this.taps += 1)),
            )
    }
}

fn surface(
    cx: &mut TestAppContext,
    stop: bool,
) -> (gpui::Entity<Surface>, &mut VisualTestContext, Point<Pixels>) {
    let (view, cx) = cx.add_window_view(|_, _| Surface {
        stop,
        taps: 0,
        steps: Vec::new(),
    });
    cx.simulate_resize(size(px(400.), px(400.)));
    cx.run_until_parked();
    (view, cx, point(px(200.), px(100.)))
}

/// The reason for `coast_stop`: without one GPUI's coast takes the next tap.
#[gpui::test]
fn a_tap_right_after_a_flick_is_a_tap_only_over_a_coast_stop(cx: &mut TestAppContext) {
    for (stop, x, y, taps) in [
        (false, -120., 0., 0),
        (true, -120., 0., 1),
        (true, 120., 0., 1),
        (true, 0., -120., 1),
    ] {
        let (view, cx, at) = surface(cx, stop);
        flick(cx, at, x, y, |cx| {
            // A try that did not coast leaves nothing behind.
            view.update(cx, |this, _| this.taps = 0);
        });
        frames(cx, 1);
        tap(cx, at);
        assert_eq!(
            view.read_with(cx, |this, _| this.taps),
            taps,
            "stop {stop}, flick ({x}, {y})"
        );
    }
}

/// The browser demo makes its steps with `Recognizer`; here GPUI makes them
/// from the same points. If they differ, the demo no longer shows the app.
#[gpui::test]
fn the_demos_recognizer_makes_the_same_steps_as_gpui(cx: &mut TestAppContext) {
    for (x, y, last) in [
        (-90., 12., TouchPhase::Ended),
        (60., -20., TouchPhase::Ended),
        (10., 80., TouchPhase::Ended),
        (-70., 0., TouchPhase::Cancelled),
        (-5., 2., TouchPhase::Ended),
    ] {
        let (view, cx, from) = surface(cx, true);
        drag(cx, from, x, y, last);
        let seen = view.read_with(cx, |this, _| this.steps.clone());

        let mut recognizer = Recognizer::default();
        let mut steps = Vec::new();
        let mut taps = 0;
        let mut send = |phase, part: f32| {
            let (at_x, at_y) = (f32::from(from.x) + x * part, f32::from(from.y) + y * part);
            match recognizer.pointer(7, phase, at_x, at_y, Millis(0)) {
                Recognized::Step(step) => steps.push(step),
                Recognized::Tap { .. } => taps += 1,
                _ => {}
            }
        };
        send(Phase::Started, 0.);
        for part in 1..=4 {
            send(Phase::Moved, part as f32 / 4.);
        }
        let end = if last == TouchPhase::Ended {
            Phase::Ended
        } else {
            Phase::Cancelled
        };
        send(end, 1.);
        // Momentum comes after the lift and has no place in the recognizer.
        assert_eq!(seen.get(..steps.len()), Some(&steps[..]), "({x}, {y})");
        assert!(
            seen[steps.len()..]
                .iter()
                .all(|step| step.phase != Phase::Started),
            "({x}, {y}): {seen:?}"
        );
        assert_eq!(view.read_with(cx, |this, _| this.taps), taps, "({x}, {y})");
    }
}

/// The system's Reduce Motion reaches GPUI when yebisu comes to the front.
#[gpui::test]
fn reduce_motion_follows_the_system_when_the_app_comes_to_the_front(cx: &mut TestAppContext) {
    use super::motion::SYSTEM;
    use gpui::{AppContext as _, AppLifecyclePhase as Phase};
    let view = cx.new(crate::app::Smoke::new);
    for (system, phase, expected) in [
        (true, Phase::Inactive, false),
        (true, Phase::Active, true),
        (false, Phase::Background, true),
        (false, Phase::Foreground, false),
    ] {
        SYSTEM.set(Some(system));
        view.update(cx, |this, cx| this.lifecycle(phase, cx));
        assert_eq!(cx.update(|cx| cx.reduce_motion()), expected, "{phase:?}");
    }
}

/// Settings and yebisu side by side in Split View: neither leaves the front
/// when the switch is turned, so no phase says so.
#[gpui::test]
fn reduce_motion_follows_a_change_made_beside_the_app(cx: &mut TestAppContext) {
    use super::motion::SYSTEM;
    let (_view, cx) = cx.add_window_view(|_, cx| crate::app::Smoke::new(cx));
    for system in [true, false] {
        SYSTEM.set(Some(system));
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
        cx.run_until_parked();
        assert_eq!(cx.update(|_, cx| cx.reduce_motion()), system);
    }
}
