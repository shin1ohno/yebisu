//! A swipe on the terminal as an arrow key (issue 2082), with raw touches
//! through GPUI's recognizer, to what the peer receives.
use super::{
    bar_tests::down,
    quick_tests::{arrived, bare, bounds, sent, tap},
    tests::{set_insets, wait_for_terminal},
    *,
};
use crate::handoff_view::touch_selection_fixture::touch;
use gpui::{Entity, Pixels, Point, TestAppContext, TouchPhase, VisualTestContext};
use sheprd_client::protocol::{ClientKeyCode, ClientPaneInputEvent};
use std::time::Duration;

const ON: &str = "shell-overflow-item-Swipe for arrow keys";
const OFF: &str = "shell-overflow-item-Swipe to scroll";
const CHIP: &str = "shell-swipe-arrows";

fn arrow(code: ClientKeyCode) -> ClientPaneInputEvent {
    down(code, 0)
}

/// Chooses the row `label` of the … menu.
fn choose(view: &Entity<Smoke>, cx: &mut VisualTestContext, label: &'static str) {
    view.update(cx, |app, cx| {
        app.shell.frame.overflow_open = true;
        cx.notify();
    });
    cx.run_until_parked();
    let row = bounds(cx, label).center();
    tap(cx, row);
    assert!(cx.debug_bounds(label).is_none(), "the menu is still open");
}

/// Moves a finger from the terminal's middle by `(x, y)` in small steps, as
/// a real one does, and leaves it there.
fn swipe(cx: &mut VisualTestContext, (x, y): (f32, f32)) -> Point<Pixels> {
    let from = bounds(cx, "shell-terminal").center();
    touch(cx, 3, TouchPhase::Started, from);
    for step in 1..=10 {
        let part = step as f32 / 10.;
        let at = from + point(px(x * part), px(y * part));
        touch(cx, 3, TouchPhase::Moved, at);
    }
    cx.run_until_parked();
    from + point(px(x), px(y))
}

/// Lifts the finger while it moves: what it scrolls coasts on.
fn fling(cx: &mut VisualTestContext, at: Point<Pixels>) {
    touch(cx, 3, TouchPhase::Ended, at);
    cx.run_until_parked();
}

/// Lifts a finger that rested, so nothing coasts and the next touch can be a
/// tap. GPUI measures the rest on the real clock.
fn lift(cx: &mut VisualTestContext, at: Point<Pixels>) {
    std::thread::sleep(Duration::from_millis(50));
    fling(cx, at);
}

fn wait(cx: &mut VisualTestContext, ms: u64) {
    cx.executor().advance_clock(Duration::from_millis(ms));
    cx.run_until_parked();
}

fn keys(events: Vec<ClientPaneInputEvent>) -> usize {
    let keys = events.iter();
    keys.filter(|event| matches!(event, ClientPaneInputEvent::Key { .. }))
        .count()
}

/// Off by default: a swipe scrolls. Turned on in the … menu it sends one
/// arrow, scrolls nothing and leaves a tap as it was; the chip in the status
/// bar and the menu turn it off.
#[gpui::test]
fn issue_2082_a_swipe_on_the_terminal_sends_an_arrow_when_asked(cx: &mut TestAppContext) {
    let directions = [
        ((0., -90.), ClientKeyCode::Up),
        ((0., 90.), ClientKeyCode::Down),
        ((-90., 0.), ClientKeyCode::Left),
        ((90., 0.), ClientKeyCode::Right),
    ];
    for width in [1376., 340.] {
        let (view, cx, replies) = bare(cx, width);
        assert!(cx.debug_bounds(CHIP).is_none());
        for (by, _) in directions.clone() {
            let at = swipe(cx, by);
            lift(cx, at);
        }
        assert_eq!(
            keys(sent(&view, cx, &replies)),
            0,
            "{width}: off by default"
        );

        choose(&view, cx, ON);
        assert!(cx.debug_bounds(CHIP).is_some(), "{width}: it does not show");
        for (by, code) in directions.clone() {
            for end in [fling, lift] {
                let at = swipe(cx, by);
                end(cx, at);
                wait(cx, 1000);
                let sent = sent(&view, cx, &replies);
                assert_eq!(sent, [arrow(code.clone())], "{width} {by:?}");
            }
        }
        // Too short to mean anything, and a tap.
        let at = swipe(cx, (0., -16.));
        lift(cx, at);
        let middle = bounds(cx, "shell-terminal").center();
        tap(cx, middle);
        assert_eq!(keys(sent(&view, cx, &replies)), 0, "{width}");

        let chip = bounds(cx, CHIP);
        assert!(chip.size.height >= px(44.), "{chip:?}");
        tap(cx, chip.center());
        assert!(cx.debug_bounds(CHIP).is_none());
        let at = swipe(cx, (0., -90.));
        lift(cx, at);
        assert_eq!(keys(sent(&view, cx, &replies)), 0, "{width}: off again");
        choose(&view, cx, ON);
        choose(&view, cx, OFF);
        assert!(cx.debug_bounds(CHIP).is_none());
    }
}

/// Held, it repeats as the arrow key does, and the lift ends it.
#[gpui::test]
fn issue_2082_a_held_swipe_repeats_until_the_lift(cx: &mut TestAppContext) {
    let (view, cx, replies) = bare(cx, 1376.);
    choose(&view, cx, ON);
    let at = swipe(cx, (0., -60.));
    wait(cx, 510);
    assert_eq!(arrived(&view, cx, &replies), arrow(ClientKeyCode::Up));
    wait(cx, 110);
    assert_eq!(arrived(&view, cx, &replies), arrow(ClientKeyCode::Up));
    lift(cx, at);
    wait(cx, 2000);
    assert_eq!(sent(&view, cx, &replies), []);
    // Back where it began, it names no arrow.
    let start = bounds(cx, "shell-terminal").center();
    swipe(cx, (0., -60.));
    touch(cx, 3, TouchPhase::Moved, start);
    cx.run_until_parked();
    wait(cx, 2000);
    lift(cx, start);
    assert_eq!(sent(&view, cx, &replies), []);
}

/// The software keyboard hides the status bar's arrow key, not the mode; and
/// a finger that is down when the app leaves ends as on that key (#2156).
#[gpui::test]
fn a_swipe_works_over_the_keyboard_and_ends_with_the_app(cx: &mut TestAppContext) {
    let (view, cx, replies) = bare(cx, 1376.);
    choose(&view, cx, ON);
    set_insets(&view, cx, 300., false);
    wait_for_terminal(&view, cx);
    let at = swipe(cx, (90., 0.));
    lift(cx, at);
    assert_eq!(sent(&view, cx, &replies), [arrow(ClientKeyCode::Right)]);
    let at = swipe(cx, (90., 0.));
    view.update(cx, |app, cx| {
        app.lifecycle(gpui::AppLifecyclePhase::Inactive, cx);
    });
    wait(cx, 3000);
    lift(cx, at);
    view.update(cx, |app, cx| {
        app.lifecycle(gpui::AppLifecyclePhase::Active, cx);
    });
    assert_eq!(sent(&view, cx, &replies), []);
}

/// A trackpad and a mouse wheel still scroll: only a finger swipes.
#[gpui::test]
fn a_trackpad_scrolls_while_a_swipe_sends_arrows(cx: &mut TestAppContext) {
    let (view, cx, replies) = bare(cx, 1376.);
    choose(&view, cx, ON);
    let position = bounds(cx, "shell-terminal").center();
    for touch_phase in [TouchPhase::Started, TouchPhase::Moved, TouchPhase::Ended] {
        cx.simulate_event(gpui::ScrollEvent {
            position,
            delta: gpui::ScrollDelta::Pixels(point(px(0.), px(90.))),
            touch_phase,
            ..Default::default()
        });
    }
    cx.run_until_parked();
    assert_eq!(keys(sent(&view, cx, &replies)), 0);
}
