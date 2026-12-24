#![cfg(any())] // PORTING: not adapted to the input port yet
//! T11 of the finger drag selection plan on the L66 link fixture: in
//! Select mode a finger tap with a trusted Command still opens the link,
//! because the touch drag offer is declined; an unmodified finger drag
//! over the same link selects and opens nothing.
use super::tap::{command, connected, finger, received, target};
use crate::{app::Smoke, terminal_links::qa};
use gpui::{
    Entity, Modifiers, TestAppContext, TouchEvent, TouchId, TouchPhase, VisualTestContext, point,
    px,
};

fn select_on(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    // A finger lands on an active scene.
    cx.update(|window, _| window.activate_window());
    view.update(cx, |this, _| {
        this.terminal.size = None;
        this.sync_input(None, cx);
        this.toggle_selection();
    });
    cx.run_until_parked();
    ready(view, cx);
}

fn ready(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    view.update(cx, |this, _| {
        this.terminal.size = None;
        this.sync_input(None, cx);
    });
}

#[gpui::test]
fn select_mode_keeps_a_command_tap_on_a_link(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx);
    let at = target(&view, cx, "plain");
    select_on(&view, cx);
    cx.simulate_modifiers_change(command());
    ready(&view, cx);
    finger(cx, at);
    assert_eq!(cx.opened_url().as_deref(), Some(qa::PLAIN));
    view.read_with(cx, |this, _| {
        assert!(this.handoff.touch_owner.is_none(), "the tap was claimed");
        assert!(this.handoff.selection.is_none(), "the tap selected");
    });
    cx.simulate_modifiers_change(Modifiers::default());
    assert_eq!(received(&view, cx, &wire), [], "Command + tap sent input");
}

#[gpui::test]
fn an_unmodified_finger_drag_over_a_link_selects_and_opens_nothing(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx);
    let at = target(&view, cx, "plain");
    select_on(&view, cx);
    let width = view.read_with(cx, |this, _| this.terminal.geometry.cell_width);
    let to = at + point(px(3. * width), px(0.));
    for (phase, position) in [
        (TouchPhase::Started, at),
        (TouchPhase::Moved, to),
        (TouchPhase::Ended, to),
    ] {
        cx.simulate_event(TouchEvent {
            id: TouchId(67),
            phase,
            position,
            predicted_position: None,
            force: None,
        });
    }
    cx.run_until_parked();
    assert_eq!(cx.opened_url(), None, "a selecting drag opened the link");
    view.read_with(cx, |this, _| {
        let selection = this.handoff.selection.as_ref();
        assert!(
            selection.is_some_and(|s| s.anchor != s.end && !s.dragging),
            "the drag did not select"
        );
    });
    assert_eq!(received(&view, cx, &wire), [], "the drag sent input");
}
