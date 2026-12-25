//! Settings › Input › Scroll speed, and what a tap does to the keyboard.
use super::*;
use crate::settings::feel::ScrollSpeed;
use gpui::{Edges, MouseButton, WindowInsets};

const HALF: ScrollSpeed = ScrollSpeed::OFFERED[0].0;

fn speed(view: &Entity<Smoke>, cx: &mut VisualTestContext, speed: ScrollSpeed) {
    view.update(cx, |this, _| {
        this.feel.scroll_speed = speed;
        this.terminal.wheel = Default::default();
        this.terminal.presentation.scroll.clear();
    });
}

/// Four pans of one row in one gesture.
fn four_rows(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    wire: &Wire,
) -> Vec<(String, ClientMouseKind, u16)> {
    let at = over(view, cx, FOCUSED);
    let row = cell_height(view, cx);
    for phase in [
        TouchPhase::Started,
        TouchPhase::Moved,
        TouchPhase::Moved,
        TouchPhase::Moved,
    ] {
        scroll(view, cx, at, pixels(0., row), phase);
    }
    wheels(view, cx, wire)
}

/// herdr-app #653: at half speed a pan of four rows is two, its half rows
/// kept between events, for the scrollback, drawn between rows or not, and
/// for a program that reads the wheel. A notch and a sideways pan follow too.
#[gpui::test]
fn issue_653_the_scroll_speed_scales_every_scroll(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx);
    let lines = |sent: &[(String, ClientMouseKind, u16)]| {
        assert!(
            sent.iter()
                .all(|(_, kind, _)| *kind == ClientMouseKind::ScrollUp),
            "{sent:?}"
        );
        sent.iter().map(|(_, _, lines)| lines).sum::<u16>()
    };
    install(&view, cx, single(|_| {}));
    assert_eq!(lines(&four_rows(&view, cx, &wire)), 4, "the default");
    speed(&view, cx, HALF);
    assert_eq!(lines(&four_rows(&view, cx, &wire)), 2, "the scrollback");
    speed(&view, cx, HALF);
    install(
        &view,
        cx,
        single(|p| {
            p.scroll = Some(PaneSurfaceScrollMetrics {
                offset_from_bottom: 0,
                max_offset_from_bottom: 500,
                viewport_rows: 24,
            })
        }),
    );
    let smooth = lines(&four_rows(&view, cx, &wire));
    assert!((2..=3).contains(&smooth), "between rows: {smooth}");
    install(&view, cx, single(|p| p.mouse_reporting = true));
    speed(&view, cx, HALF);
    assert_eq!(four_rows(&view, cx, &wire), vec![up(FOCUSED, 1); 2]);
    let at = over(&view, cx, FOCUSED);
    let width = view.read_with(cx, |this, _| this.terminal.geometry.cell_width);
    scroll(&view, cx, at, pixels(4. * width, 0.), TouchPhase::Started);
    assert_eq!(
        wheels(&view, cx, &wire),
        vec![(FOCUSED.to_owned(), ClientMouseKind::ScrollLeft, 1); 2]
    );
    install(&view, cx, single(|_| {}));
    speed(&view, cx, ScrollSpeed::OFFERED[4].0);
    let notch = f32::from(crate::upstream::wheel::PLATFORM_NOTCH_LINES);
    let delta = ScrollDelta::Lines(point(0., notch));
    scroll(&view, cx, at, delta, TouchPhase::Moved);
    assert_eq!(wheels(&view, cx, &wire), [up(FOCUSED, 6)]);
}

/// A docked software keyboard, or none.
fn keyboard(view: &Entity<Smoke>, cx: &mut VisualTestContext, height: f32) {
    view.update(cx, |this, cx| {
        this.shell.fit.insets = Some(WindowInsets {
            ime: Edges {
                bottom: px(height),
                ..Default::default()
            },
            ..Default::default()
        });
        cx.notify();
    });
    cx.run_until_parked();
}

/// herdr-app #1173: with the setting a tap puts the docked keyboard away and
/// the next brings it back; a drag, a hold and Select mode leave it, and
/// without the setting every tap asks for it as before.
#[gpui::test]
fn issue_1173_a_tap_hides_the_keyboard_and_the_next_brings_it_back(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx);
    install(&view, cx, single(|_| {}));
    let (send, records) = mpsc::sync_channel(256);
    view.update(cx, |this, _| {
        this.observation = crate::observation::Observation::injected(send);
    });
    let taken = || {
        records
            .try_iter()
            .filter(|record| record["kind"] == "keyboard-tap")
            .map(|record| record["hides"] == true)
            .collect::<Vec<_>>()
    };
    let press = |cx: &mut VisualTestContext, columns: f32| {
        ready(&view, cx);
        let from = over(&view, cx, FOCUSED);
        let width = view.read_with(cx, |this, _| this.terminal.geometry.cell_width);
        let to = from + point(px(columns * width), px(0.));
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
        cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
    };
    messages(&view, cx, &wire);
    // Both ways to start a selection reach a tap by their own code.
    for drag_select in [true, false] {
        view.update(cx, |this, _| {
            this.handoff.drag_select = drag_select;
            this.feel.tap_hides_keyboard = false;
        });
        keyboard(&view, cx, 400.);
        press(cx, 0.);
        assert_eq!(taken(), [false], "drag {drag_select}: the default asks");
        view.update(cx, |this, _| this.feel.tap_hides_keyboard = true);
        press(cx, 0.);
        assert_eq!(taken(), [true], "drag {drag_select}: hidden");
        press(cx, 6.);
        assert_eq!(taken(), [false; 0], "drag {drag_select}: a drag");
        view.update(cx, |this, _| this.toggle_selection());
        press(cx, 0.);
        assert_eq!(taken(), [false; 0], "drag {drag_select}: Select mode");
        view.update(cx, |this, _| this.toggle_selection());
        keyboard(&view, cx, 0.);
        press(cx, 0.);
        assert_eq!(taken(), [false], "drag {drag_select}: back again");
        // The bar a hardware keyboard shows is no keyboard to hide.
        keyboard(&view, cx, 60.);
        press(cx, 0.);
        assert_eq!(taken(), [false], "drag {drag_select}: a hardware keyboard");
    }
    let mut sent = messages(&view, cx, &wire);
    sent.retain(|message| !matches!(message, ClientMessage::ClientShellResize { .. }));
    assert!(sent.is_empty(), "a tap typed: {sent:?}");
}

/// #1173 for a tap that a program takes: it presses there and does to the
/// keyboard what any tap does, once, however selections start. The second
/// click of a quick pair leaves the keyboard alone.
#[gpui::test]
fn issue_1173_a_tap_on_a_program_hides_the_keyboard_too(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx);
    install(&view, cx, single(|pane| pane.mouse_reporting = true));
    let (send, records) = mpsc::sync_channel(256);
    view.update(cx, |this, _| {
        this.observation = crate::observation::Observation::injected(send);
    });
    let hides = || {
        let taps = records.try_iter().filter(|r| r["kind"] == "keyboard-tap");
        taps.map(|r| r["hides"] == true).collect::<Vec<_>>()
    };
    let at = over(&view, cx, FOCUSED);
    // A keyboard that comes up while the finger is still down stays.
    let click = |cx: &mut VisualTestContext, count: usize, rising: bool| {
        ready(&view, cx);
        cx.simulate_event(gpui::MouseDownEvent {
            position: at,
            click_count: count,
            ..Default::default()
        });
        if rising {
            keyboard(&view, cx, 400.);
        }
        ready(&view, cx);
        cx.simulate_event(gpui::MouseUpEvent {
            position: at,
            click_count: count,
            ..Default::default()
        });
        cx.run_until_parked();
    };
    messages(&view, cx, &wire);
    for drag_select in [true, false] {
        view.update(cx, |this, _| {
            this.handoff.drag_select = drag_select;
            this.feel.tap_hides_keyboard = false;
        });
        keyboard(&view, cx, 400.);
        click(cx, 1, false);
        assert_eq!(hides(), [false], "drag {drag_select}: the default asks");
        view.update(cx, |this, _| this.feel.tap_hides_keyboard = true);
        click(cx, 1, false);
        assert_eq!(hides(), [true], "drag {drag_select}: hidden");
        assert_eq!(wheels(&view, cx, &wire).len(), 4, "both taps reached it");
        if drag_select {
            keyboard(&view, cx, 0.);
            click(cx, 2, false);
            assert_eq!(hides(), [false; 0], "the second of a quick pair");
            assert_eq!(wheels(&view, cx, &wire).len(), 2, "is the program's");
        }
        keyboard(&view, cx, 0.);
        click(cx, 1, !drag_select);
        assert_eq!(hides(), [false], "drag {drag_select}: back again");
        wheels(&view, cx, &wire);
    }
}
