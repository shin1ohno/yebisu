//! The drawn frame with the sidebar on the right (Settings › Sidebar › Side).
use super::overlay_tests::terminal;
use crate::{app::Smoke, layout::SidebarSide};
use gpui::{Bounds, Edges, Entity, Pixels, TestAppContext, VisualTestContext, px, size};

fn draw(view: &Entity<Smoke>, cx: &mut VisualTestContext, change: impl FnOnce(&mut Smoke)) {
    view.update(cx, |this, cx| {
        change(this);
        cx.notify();
    });
    cx.run_until_parked();
}

fn bounds(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} not painted"))
}

#[gpui::test]
fn issue_1731_the_sidebar_is_drawn_on_the_right(cx: &mut TestAppContext) {
    let (view, cx) = terminal(cx);
    assert_eq!(bounds(cx, "shell-sidebar-list").left(), px(0.));
    assert_eq!(bounds(cx, "shell-terminal").left(), px(301.));

    draw(&view, cx, |this| {
        this.look.sidebar_side = SidebarSide::Right;
    });
    let list = bounds(cx, "shell-sidebar-list");
    assert_eq!((list.left(), list.right()), (px(900.), px(1200.)));
    let body = bounds(cx, "shell-terminal");
    assert_eq!((body.left(), body.right()), (px(0.), px(899.)));
    let canvas = view.read_with(cx, |this, _| this.terminal.canvas_bounds);
    let canvas = canvas.unwrap_or_else(|| panic!("no terminal canvas"));
    assert!(canvas.left() >= px(0.) && canvas.right() <= px(899.));

    draw(&view, cx, |this| this.actions.board_hidden = true);
    let item = bounds(cx, "rail-item-0");
    assert!(item.left() >= px(1128.) && item.right() <= px(1200.));
    let body = bounds(cx, "shell-terminal");
    assert_eq!((body.left(), body.right()), (px(0.), px(1127.)));
}

#[gpui::test]
fn issue_1731_window_controls_stay_clear_of_the_tab_row(cx: &mut TestAppContext) {
    let (view, cx) = terminal(cx);
    draw(&view, cx, |this| {
        this.look.sidebar_side = SidebarSide::Right;
    });
    let before = bounds(cx, "shell-tab-strip");
    draw(&view, cx, |this| {
        this.shell.fit.window_controls = Some(Edges {
            left: px(66.),
            right: px(9.5),
            ..Edges::default()
        });
    });
    let after = bounds(cx, "shell-tab-strip");
    assert_eq!(after.left(), before.left() + px(66.));
    // The buttons at the row's end stay beside the sidebar.
    assert_eq!(bounds(cx, "shell-tab-pinned").right(), px(899.));
}

#[gpui::test]
fn issue_1731_a_narrow_window_opens_its_menu_from_the_right(cx: &mut TestAppContext) {
    let (view, cx) = terminal(cx);
    cx.simulate_resize(size(px(340.), px(1000.)));
    for (side, edges) in [
        (SidebarSide::Left, (0., 300.)),
        (SidebarSide::Right, (40., 340.)),
    ] {
        draw(&view, cx, |this| this.look.sidebar_side = side);
        let menu = bounds(cx, "shell-compact-menu").center();
        cx.simulate_click(menu, Default::default());
        cx.run_until_parked();
        let panel = bounds(cx, "shell-compact-sidebar");
        assert_eq!((panel.left(), panel.right()), (px(edges.0), px(edges.1)));
        let close = bounds(cx, "shell-compact-close-menu").center();
        cx.simulate_click(close, Default::default());
        cx.run_until_parked();
        assert!(cx.debug_bounds("shell-compact-sidebar").is_none());
    }
}
