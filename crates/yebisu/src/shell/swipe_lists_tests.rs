//! A sideways pan that starts on a sidebar row is the row's swipe; the list
//! under it must stay where it is, in both layouts.
use super::touch::{drag, tap};
use crate::app::Smoke;
use gpui::{Entity, ScrollHandle, TestAppContext, TouchPhase, VisualTestContext, px, size};

/// Forty saved hosts in a window of `width`, so that the list scrolls.
fn hosts(cx: &mut TestAppContext, width: f32) -> (Entity<Smoke>, &mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(width), px(700.)));
    let (client, _) =
        crate::mock_peer::connect_quiet().unwrap_or_else(|error| panic!("peer: {error}"));
    view.update(cx, |this, cx| {
        this.setup.hosts = (0..40).map(|n| format!("dev@host-{n}.invalid")).collect();
        this.setup.loaded = true;
        this.shell.hosts_sheet.auto_opened = true;
        this.select_host("dev@host-0.invalid");
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
        this.terminal.open = true;
        cx.notify();
    });
    cx.run_until_parked();
    (view, cx)
}

fn a_sideways_pan_moves_nothing(cx: &mut VisualTestContext, list: &ScrollHandle, name: &str) {
    assert!(list.max_offset().y > px(100.), "{name} does not overflow");
    let at = list.bounds().center();
    for x in [-90., 90.] {
        drag(cx, at, x, 0., TouchPhase::Ended);
        assert_eq!(list.offset().y, px(0.), "{name} scrolled by {x} sideways");
    }
    drag(cx, at, 0., -90., TouchPhase::Ended);
    assert!(list.offset().y < px(0.), "{name} no longer scrolls");
}

#[gpui::test]
fn a_sideways_swipe_never_scrolls_the_sidebar(cx: &mut TestAppContext) {
    let (view, cx) = hosts(cx, 1376.);
    let list = view.read_with(cx, |this, _| this.shell.indicators.sidebar.handle().clone());
    a_sideways_pan_moves_nothing(cx, &list, "the sidebar");
}

#[gpui::test]
fn a_sideways_swipe_never_scrolls_the_compact_sidebar(cx: &mut TestAppContext) {
    let (view, cx) = hosts(cx, 340.);
    let menu = cx
        .debug_bounds("shell-compact-menu")
        .unwrap_or_else(|| panic!("the menu button"))
        .center();
    tap(cx, menu);
    let list = view.read_with(cx, |this, _| {
        this.shell.indicators.compact_sidebar.handle().clone()
    });
    a_sideways_pan_moves_nothing(cx, &list, "the compact sidebar");
}
