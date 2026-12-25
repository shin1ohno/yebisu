//! herdr-app issue 1947: a name the rail cuts is shown under the pointer.
use super::canvas::show;
use crate::app::Smoke;
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, point, px};
use sheprd_client::protocol::ClientShellSnapshot;
use std::{sync::Arc, time::Duration};

const LONG: &str = "session-search-with-a-name-too-long-for-one-line";
const TIP: &str = "rail-tooltip";

fn to(cx: &mut VisualTestContext, at: gpui::Point<gpui::Pixels>, wait: u64) {
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.executor().advance_clock(Duration::from_millis(wait));
    cx.run_until_parked();
}

/// The first space is called `name`.
fn named(view: &Entity<Smoke>, cx: &mut VisualTestContext, name: &str) {
    view.update(cx, |this, cx| {
        let snap = include_str!("../../../fixtures/endpoint-snapshot-v1.json");
        let mut snap: ClientShellSnapshot =
            serde_json::from_str(snap).unwrap_or_else(|error| panic!("fixture: {error}"));
        snap.workspaces[0].label = name.into();
        this.terminal.live.connected = true;
        this.terminal.live.snapshot = Some(Arc::new(snap));
        cx.notify();
    });
    cx.run_until_parked();
}

#[gpui::test]
fn issue_1947_a_cut_name_is_shown_in_full_under_the_pointer(cx: &mut TestAppContext) {
    let (view, cx) = show(cx, "pro-dev");
    named(&view, cx, LONG);
    let row = cx.debug_bounds("rail-item-2");
    let row = row.unwrap_or_else(|| panic!("the space's row")).center();
    let away = point(px(700.), px(500.));
    to(cx, row, 100);
    assert!(cx.debug_bounds(TIP).is_none(), "not while passing by");
    to(cx, row, 60);
    let tip = cx.debug_bounds(TIP).unwrap_or_else(|| panic!("the name"));
    assert!(tip.left() >= px(72.));
    view.read_with(cx, |this, _| {
        let text = this.rail_hint_text().unwrap_or_default();
        assert!(text.contains(LONG), "{text}");
    });
    to(cx, away, 500);
    assert!(cx.debug_bounds(TIP).is_none());
    // A press takes it away too.
    to(cx, row, 200);
    assert!(cx.debug_bounds(TIP).is_some());
    cx.simulate_mouse_down(row, gpui::MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert!(cx.debug_bounds(TIP).is_none());
    cx.simulate_mouse_up(away, gpui::MouseButton::Left, Modifiers::none());
    to(cx, away, 0);
    // With the rail on the right the name stands on its left.
    view.update(cx, |this, cx| {
        this.look.sidebar_side = crate::layout::SidebarSide::Right;
        cx.notify();
    });
    cx.run_until_parked();
    let row = cx.debug_bounds("rail-item-2");
    let row = row.unwrap_or_else(|| panic!("the row on the right"));
    to(cx, row.center(), 200);
    let tip = cx.debug_bounds(TIP).unwrap_or_else(|| panic!("the name"));
    assert!(tip.right() <= row.left(), "{tip:?} beside {row:?}");
}

/// The name belongs to the row that is there now, and to a rail that is on
/// screen; one of any length fits the window.
#[gpui::test]
fn a_shown_name_goes_with_its_row_and_its_rail(cx: &mut TestAppContext) {
    let (view, cx) = show(cx, "pro-dev");
    named(&view, cx, LONG);
    let row = cx.debug_bounds("rail-item-2");
    let row = row.unwrap_or_else(|| panic!("the space's row")).center();
    to(cx, row, 200);
    assert!(cx.debug_bounds(TIP).is_some());
    named(&view, cx, "another");
    assert!(cx.debug_bounds(TIP).is_none(), "the row has another name");
    to(cx, point(px(700.), px(500.)), 200);
    to(cx, row, 200);
    assert!(cx.debug_bounds(TIP).is_some());
    for hidden in [false, true] {
        view.update(cx, |this, cx| {
            this.actions.board_hidden = hidden;
            cx.notify();
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds(TIP).is_none(), "rail: {hidden}");
    }
    to(cx, point(px(700.), px(500.)), 200);
    named(&view, cx, &"long name ".repeat(400));
    to(cx, row, 200);
    let tip = cx.debug_bounds(TIP).unwrap_or_else(|| panic!("the name"));
    let window = cx.update(|window, _| window.viewport_size());
    assert!(
        tip.right() <= window.width && tip.size.height <= window.height / 2.,
        "{tip:?}"
    );
}
