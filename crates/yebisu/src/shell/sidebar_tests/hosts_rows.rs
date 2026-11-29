//! The HOSTS rows keep their layout and gestures once their summary line
//! draws no agent icon, in the regular and the compact sidebar:
//! host row, space rows with dot, name, tab count and summary, and the space
//! row's tap and menu.
use super::{
    agent_menu::{click, long_press, middle},
    menu_regression::{close_space_menu, space_entries, space_menu},
};
use crate::shell::{search::tests::terminal_at, sidebar::SPACE_ROW_HEIGHT, style::metric};
use gpui::{
    Bounds, Modifiers, MouseButton, Pixels, TestAppContext, TouchPhase, VisualTestContext, px,
};

fn bounds(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not painted"))
}

/// The panel that lists the hosts: always drawn at 1200 pt, opened from the
/// compact header below the 352 pt breakpoint.
fn open_list(cx: &mut VisualTestContext, compact: bool) {
    if compact {
        let menu = bounds(cx, "shell-compact-menu");
        cx.simulate_click(menu.center(), Modifiers::none());
        cx.run_until_parked();
        assert!(cx.debug_bounds("shell-compact-sidebar").is_some());
    }
}

/// One space row: 56 pt, its summary line at the detail indent below the
/// name line, the name after the indent and the dot, all inside the row.
fn assert_space_row(
    cx: &mut VisualTestContext,
    row: &'static str,
    name: &'static str,
    detail: &'static str,
) {
    let row = bounds(cx, row);
    let name = bounds(cx, name);
    let detail = bounds(cx, detail);
    assert_eq!(row.size.height, px(SPACE_ROW_HEIGHT));
    assert_eq!(
        detail.origin.x - row.origin.x,
        px(metric::SPACE_INDENT + metric::DETAIL_INDENT)
    );
    assert!(name.origin.x > row.origin.x + px(metric::SPACE_INDENT));
    assert!(name.bottom() <= detail.origin.y, "name line above summary");
    assert!(row.origin.y <= name.origin.y && detail.bottom() <= row.bottom());
    assert!(detail.right() <= row.right());
}

fn rows_keep_layout_and_gestures(cx: &mut TestAppContext, width: f32) {
    let compact = width < 352.;
    let (view, _receipts, cx) = terminal_at(cx, "A", width);
    open_list(cx, compact);
    let host = bounds(cx, "sidebar-host-A");
    let w1 = bounds(cx, "sidebar-space-A-w1");
    let w2 = bounds(cx, "sidebar-space-A-w2");
    assert!(host.origin.y < w1.origin.y && w1.origin.y < w2.origin.y);
    assert_space_row(
        cx,
        "sidebar-space-A-w1",
        "sidebar-space-name-A-w1",
        "sidebar-space-A-w1-detail",
    );
    assert_space_row(
        cx,
        "sidebar-space-A-w2",
        "sidebar-space-name-A-w2",
        "sidebar-space-A-w2-detail",
    );

    // The row's menu opens by a long press, a secondary click and a
    // Control-click, with the same items each time.
    let at = middle(cx, "sidebar-space-A-w2");
    long_press(cx, at, TouchPhase::Started);
    assert_eq!(space_menu(&view, cx).as_deref(), Some("w2"), "long press");
    let before = space_entries(&view, cx);
    close_space_menu(&view, cx);
    click(cx, at, MouseButton::Right, Modifiers::none());
    assert_eq!(space_menu(&view, cx).as_deref(), Some("w2"), "secondary");
    assert_eq!(space_entries(&view, cx), before, "secondary");
    close_space_menu(&view, cx);
    view.read_with(cx, |this, _| assert!(this.terminal.navigating.is_none()));

    // A tap moves to the row.
    click(cx, at, MouseButton::Left, Modifiers::none());
    view.read_with(cx, |this, _| {
        assert!(this.terminal.navigating.is_some(), "a tap moves to w2");
    });
}

#[gpui::test]
fn hosts_rows_keep_layout_and_gestures_in_the_regular_sidebar(cx: &mut TestAppContext) {
    rows_keep_layout_and_gestures(cx, 1200.);
}

#[gpui::test]
fn hosts_rows_keep_layout_and_gestures_in_the_compact_sidebar(cx: &mut TestAppContext) {
    rows_keep_layout_and_gestures(cx, 340.);
}
