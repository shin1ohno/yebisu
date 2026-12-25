//! #1526, #1524: a selection made by a double or triple tap copies, types
//! on and opens its menu as a dragged one does. Raw `TouchEvent`s.
use super::touch_selection_fixture::*;
use crate::app::Smoke;
use gpui::{
    ClipboardItem, Entity, Modifiers, MouseButton, TestAppContext, TouchPhase, VisualTestContext,
};
use sheprd_client::protocol::ClientPaneInputEvent;

/// `taps` quick taps on cell (10, 5), with Start: Select.
fn tapped(
    cx: &mut TestAppContext,
    taps: usize,
    copy_on_select: bool,
) -> (Entity<Smoke>, &mut VisualTestContext, Wire) {
    let (view, cx, wire) = connected(cx, "multi-tap");
    view.update(cx, |this, _| {
        this.handoff.drag_select = false;
        this.handoff.copy_on_select = copy_on_select;
    });
    cx.write_to_clipboard(ClipboardItem::new_string("untouched".into()));
    tap(&view, cx, taps);
    (view, cx, wire)
}

/// The cell between two words, or the whole line.
fn taken(taps: usize) -> Range {
    match taps {
        2 => ((10, 5), (10, 5), false),
        _ => ((0, 5), (16, 5), false),
    }
}

fn tap(view: &Entity<Smoke>, cx: &mut VisualTestContext, taps: usize) {
    let at = cell(view, cx, 10, 5);
    for _ in 0..taps {
        ready(view, cx);
        touch(cx, 90, TouchPhase::Started, at);
        touch(cx, 90, TouchPhase::Ended, at);
    }
    cx.run_until_parked();
    assert_eq!(range(view, cx), Some(taken(taps)));
}

#[gpui::test]
fn issue_1526_a_double_or_triple_tap_copies_on_selection(cx: &mut TestAppContext) {
    // The second tap of three makes a selection of its own.
    for (taps, copies) in [(2, 1), (3, 2)] {
        let (view, cx, _wire) = tapped(cx, taps, true);
        let text = selected(&view, cx);
        assert!(text.is_some(), "{taps} taps");
        assert_eq!(clipboard(cx), text, "{taps} taps");
        assert_eq!(writes(&view, cx), copies, "{taps} taps");
    }
    let (view, cx, _wire) = tapped(cx, 2, false);
    assert_eq!(writes(&view, cx), 0, "Copy: Manual");
    assert_eq!(clipboard(cx).as_deref(), Some("untouched"));
}

#[gpui::test]
fn issue_1524_the_next_key_after_a_triple_tap_reaches_the_terminal(cx: &mut TestAppContext) {
    for taps in [2, 3] {
        let (view, cx, wire) = tapped(cx, taps, false);
        assert!(view.read_with(cx, |this, _| this.handoff.blocks_input()));
        ready(&view, cx);
        cx.simulate_keystrokes("k");
        ready(&view, cx);
        view.update(cx, |this, _| this.flush_terminal());
        assert_eq!(
            received(&view, cx, &wire),
            [ClientPaneInputEvent::TextCommit("k".into())],
            "{taps} taps"
        );
        assert!(!view.read_with(cx, |this, _| this.handoff.blocks_input()));
    }
}

#[gpui::test]
fn issue_1524_a_secondary_click_after_a_triple_tap_opens_the_edit_bar(cx: &mut TestAppContext) {
    let (view, cx, wire) = tapped(cx, 3, false);
    let text = selected(&view, cx);
    let bar = |cx: &mut VisualTestContext| {
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        cx.debug_bounds("edit-bar")
            .unwrap_or_else(|| panic!("no edit bar"))
    };
    let before = bar(cx);
    let at = cell(&view, cx, 20, 12);
    cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
    assert_ne!(bar(cx), before, "the click did not move the bar");
    for item in [
        "edit-bar-copy",
        "edit-bar-copy-one-line",
        "edit-bar-paste",
        "edit-bar-paste-image",
        "edit-bar-cancel",
    ] {
        assert!(cx.debug_bounds(item).is_some(), "{item} is not drawn");
    }
    assert_eq!(range(&view, cx), Some(taken(3)));
    assert_eq!(selected(&view, cx), text);
    assert_eq!(received(&view, cx, &wire), []);
}
