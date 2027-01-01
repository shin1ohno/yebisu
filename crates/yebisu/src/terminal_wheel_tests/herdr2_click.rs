//! Issue 1412: the click that brings yebisu forward, or that lands on another
//! pane, answers no prompt in a program that reads the mouse, on Herdr 1 and
//! Herdr 2.
use super::super::*;
use super::{REPORT_MOUSE, pump, start, typed};
use gpui::{MouseButton, MouseDownEvent, MouseUpEvent};

/// A click whose press activates the window. On a pane in the `back` also one
/// that does not, and a tap; in front those are the program's
/// (`terminal_tap.rs`).
fn press(cx: &mut VisualTestContext, at: Point<Pixels>, back: bool) {
    let clicks: &[bool] = if back { &[true, false] } else { &[true] };
    for &first_mouse in clicks {
        cx.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::none(),
            click_count: 1,
            first_mouse,
        });
        cx.simulate_event(MouseUpEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::none(),
            click_count: 1,
        });
    }
    let touches = [TouchPhase::Started, TouchPhase::Ended];
    for phase in touches.into_iter().filter(|_| back) {
        cx.simulate_event(TouchEvent {
            id: TouchId(1412),
            phase,
            position: at,
            predicted_position: None,
            force: None,
        });
    }
    cx.run_until_parked();
}

fn terminal_has_focus(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| view.read(cx).terminal_focus.is_focused(window))
}

#[gpui::test]
fn issue_1412_an_activating_click_sends_nothing_to_a_herdr1_program(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx);
    let mut panes = vec![pane(FOCUSED, 0, 40, 24), pane(OTHER, 40, 40, 24)];
    for pane in &mut panes {
        pane.mouse_reporting = true;
    }
    install(&view, cx, panes);
    for pane in [FOCUSED, OTHER] {
        let at = over(&view, cx, pane);
        ready(&view, cx);
        press(cx, at, pane == OTHER);
        assert!(terminal_has_focus(&view, cx), "{pane}: no focus");
        let input: Vec<_> = messages(&view, cx, &wire)
            .into_iter()
            .filter(|message| matches!(message, ClientMessage::ClientShellPaneInput { .. }))
            .collect();
        assert_eq!(input, [], "{pane}: the click reached the program");
    }
}

#[gpui::test]
fn issue_1412_an_activating_click_sends_nothing_to_a_herdr2_program(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(1000.)));
    let wire = start(&view, cx, "issue-1412-core");
    pump(&view, cx, |this| this.terminal.input.ready);
    typed(&view, cx, &wire, REPORT_MOUSE);
    typed(&view, cx, &wire, "settled");
    pump(&view, cx, |this| {
        this.terminal
            .live
            .surface
            .as_ref()
            .is_some_and(|surface| surface.panes.iter().any(|pane| pane.mouse_reporting))
    });
    let pane = view.read_with(cx, |this, _| {
        super::focused(this).unwrap_or_else(|| panic!("focus"))
    });
    let at = over(&view, cx, &pane);
    press(cx, at, false);
    assert!(terminal_has_focus(&view, cx));
    let (_, writes) = typed(&view, cx, &wire, "after-click");
    assert_eq!(writes.len(), 1, "the click reached the program: {writes:?}");
}
