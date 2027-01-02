//! #753: with a menu open, the row under the pointer is lit, and only it.
use super::*;
use crate::{
    app::Smoke,
    shell::{search::tests::terminal, sidebar::long_press::PressedRow, tab_row::menu::TabMenu},
};
use gpui::{
    Entity, Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext, point, px,
    size,
};

/// Whether `row` has the hover fill in the last drawn frame.
pub(crate) fn lit(cx: &mut VisualTestContext, row: &'static str) -> bool {
    let bounds = cx
        .debug_bounds(row)
        .unwrap_or_else(|| panic!("{row} is not painted"));
    let fill = gpui::Background::from(rgb(color::SEPARATOR));
    cx.update(|window, _| {
        let scale = window.scale_factor();
        let quads = window.painted_quads();
        quads.iter().any(|quad| {
            quad.background == fill
                && quad.bounds.size == bounds.scale(scale).size
                && quad.bounds.origin == bounds.scale(scale).origin
        })
    })
}

pub(crate) fn over(cx: &mut VisualTestContext, row: &'static str) {
    let at = cx.debug_bounds(row).map(|bounds| bounds.center());
    let at = at.unwrap_or_else(|| panic!("{row} is not painted"));
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.run_until_parked();
}

/// The light goes from `first` to `second` with the pointer.
pub(crate) fn follows(cx: &mut VisualTestContext, first: &'static str, second: &'static str) {
    assert!(!lit(cx, first) && !lit(cx, second), "lit without a pointer");
    over(cx, first);
    assert!(lit(cx, first) && !lit(cx, second), "{first}");
    over(cx, second);
    assert!(!lit(cx, first) && lit(cx, second), "{second}");
}

fn open(
    cx: &mut TestAppContext,
    menu: impl FnOnce(&mut Smoke, Point<Pixels>),
) -> (Entity<Smoke>, &mut VisualTestContext) {
    let (view, _receipts, cx) = terminal(cx);
    cx.simulate_resize(size(px(1200.), px(1000.)));
    view.update(cx, |this, cx| {
        menu(this, point(px(500.), px(300.)));
        cx.notify();
    });
    cx.run_until_parked();
    (view, cx)
}

#[gpui::test]
fn issue_753_the_more_menu_lights_the_row_under_the_pointer(cx: &mut TestAppContext) {
    let (_, cx) = open(cx, |this, _| this.shell.frame.overflow_open = true);
    follows(
        cx,
        "shell-overflow-item-Paste",
        "shell-overflow-item-Command palette",
    );
    over(cx, "shell-overflow-item-Reconnect");
    assert!(!lit(cx, "shell-overflow-item-Reconnect"), "a disabled row");
}

#[gpui::test]
fn issue_753_a_host_rows_menu_lights_the_row_under_the_pointer(cx: &mut TestAppContext) {
    let (_, cx) = open(cx, |this, at| {
        this.sidebar_long_press(PressedRow::Host("A".into()), at)
    });
    follows(
        cx,
        "sidebar-long-press-host.edit",
        "sidebar-long-press-host.forward_port",
    );
    over(cx, "sidebar-long-press-host.reconnect");
    assert!(
        !lit(cx, "sidebar-long-press-host.reconnect"),
        "a disabled row"
    );
}

#[gpui::test]
fn issue_753_a_tabs_menu_lights_the_row_under_the_pointer(cx: &mut TestAppContext) {
    let (_, cx) = open(cx, |this, at| {
        let shown = crate::board::snapshot(&this.terminal.live);
        let shown = shown.unwrap_or_else(|| panic!("no snapshot"));
        let menu = TabMenu {
            at,
            core: false,
            host: "A".into(),
            boot: shown.boot_id.clone(),
            generation: this.terminal.link.generation,
            id: shown.tabs[0].tab_id.clone(),
        };
        this.shell.rename.tab_menu = Some(menu);
    });
    follows(cx, "shell-tab-menu-rename", "shell-tab-menu-close");
}

#[gpui::test]
fn issue_753_an_agent_rows_menu_lights_the_row_under_the_pointer(cx: &mut TestAppContext) {
    let (_, cx) = open(cx, |_, _| ());
    let row = cx.debug_bounds("sidebar-agent-A-w1:p1");
    let row = row.unwrap_or_else(|| panic!("no agent row")).center();
    cx.simulate_mouse_down(row, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(row, MouseButton::Right, Modifiers::none());
    cx.run_until_parked();
    follows(cx, "sidebar-agent-open", "sidebar-agent-pin");
}
