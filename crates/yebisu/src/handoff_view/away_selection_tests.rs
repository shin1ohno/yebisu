//! Issue 2155: the person goes to another app and comes back within the
//! Background grace, so the link and its frame stay. A range that a finger or
//! a pointer was still dragging out must not stay behind the text: an inactive
//! scene may never deliver the end of the touch. A finished range stays.
use super::touch_selection_fixture::{cell, range, ready, selected, touch, writes};
use crate::{
    app::Smoke,
    palette::tests::support::{Wire, connected},
};
use gpui::{
    AppLifecyclePhase, Entity, Modifiers, MouseButton, TestAppContext, TouchPhase,
    VisualTestContext,
};
use std::time::Duration;

const FINGER: u64 = 71;

/// A connected Herdr 1 or Herdr 2 terminal whose app is granted background
/// time. Keep the wire: dropping it ends the peer.
fn terminal(cx: &mut TestAppContext, core: bool) -> (Entity<Smoke>, &mut VisualTestContext, Wire) {
    let (view, cx, wire) = connected(cx, core);
    view.update(cx, |this, _| {
        this.on_mac = false;
        this.grace.begin = crate::grace::seams::granted;
        this.grace.now = crate::grace::seams::now;
    });
    ready(&view, cx);
    (view, cx, wire)
}

/// Another app and back, with the snapshots iPadOS takes in between.
fn away_and_back(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    use AppLifecyclePhase::{Active, Background, Foreground, Inactive};
    for phase in [Inactive, Background, Foreground, Active] {
        view.update(cx, |this, cx| this.lifecycle(phase, cx));
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
    }
    ready(view, cx);
    view.read_with(cx, |this, _| {
        assert!(!this.terminal.reconnect.suspended, "the grace held");
        assert!(this.terminal.live.surface.is_some());
    });
}

fn hold_and_drag(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    let (held, end) = (cell(view, cx, 1, 1), cell(view, cx, 8, 1));
    touch(cx, FINGER, TouchPhase::Started, held);
    cx.executor().advance_clock(Duration::from_millis(501));
    cx.run_until_parked();
    touch(cx, FINGER, TouchPhase::Moved, end);
    cx.run_until_parked();
}

#[gpui::test]
fn issue_2155_a_range_under_the_finger_does_not_outlive_the_app_switch(cx: &mut TestAppContext) {
    for core in [false, true] {
        let (view, cx, _wire) = terminal(cx, core);
        hold_and_drag(&view, cx);
        assert_eq!(range(&view, cx), Some(((1, 1), (8, 1), true)), "fixture");
        let before = writes(&view, cx);
        away_and_back(&view, cx);
        assert_eq!(range(&view, cx), None, "Herdr 2: {core}");
        assert_eq!(writes(&view, cx), before, "nothing was copied");
        view.read_with(cx, |this, _| {
            assert_eq!(this.handoff.hold, None);
            assert!(!this.handoff.blocks_input(), "typing is not blocked");
        });
    }
}

#[gpui::test]
fn issue_2155_a_pointer_drag_does_not_outlive_the_app_switch(cx: &mut TestAppContext) {
    for core in [false, true] {
        let (view, cx, _wire) = terminal(cx, core);
        view.update(cx, |this, _| this.handoff.drag_select = true);
        // Below the edit bar, which a pointer's range shows from its start.
        let (start, end) = (cell(&view, cx, 1, 10), cell(&view, cx, 8, 10));
        ready(&view, cx);
        cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(end, MouseButton::Left, Modifiers::default());
        assert_eq!(range(&view, cx), Some(((1, 10), (8, 10), true)), "fixture");
        away_and_back(&view, cx);
        assert_eq!(range(&view, cx), None, "Herdr 2: {core}");
    }
}

/// What the person selected is there to be copied after a look at another app.
#[gpui::test]
fn a_finished_range_is_still_there_after_the_app_switch(cx: &mut TestAppContext) {
    for core in [false, true] {
        let (view, cx, _wire) = terminal(cx, core);
        hold_and_drag(&view, cx);
        let end = cell(&view, cx, 8, 1);
        touch(cx, FINGER, TouchPhase::Ended, end);
        cx.run_until_parked();
        let text = selected(&view, cx);
        assert!(text.is_some(), "fixture");
        away_and_back(&view, cx);
        assert_eq!(
            range(&view, cx),
            Some(((1, 1), (8, 1), false)),
            "Herdr 2: {core}"
        );
        assert_eq!(selected(&view, cx), text);
    }
}
