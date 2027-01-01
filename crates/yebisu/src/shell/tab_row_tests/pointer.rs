//! A mouse or trackpad on the tab row.
use super::*;
use crate::shell::shared_doc_rig::{Shared, block, tab};
use gpui::{Background, Hsla, Modifiers, TestAppContext, VisualTestContext, size};
use serde_json::json;

/// Two tabs of a shared space, `a` in use.
fn two_tabs<'a>(cx: &'a mut TestAppContext, name: &str) -> (Shared, &'a mut VisualTestContext) {
    let row = |id, terminal| tab(id, "row", vec![block(terminal)]);
    let doc = json!({"spaces": [
        {"id": "sp1", "name": "One", "tabs": [row("a", "t1"), row("b", "t2")]},
    ]});
    let (shared, cx) = Shared::open(cx, name, doc, &["t1", "t2"]);
    cx.simulate_resize(size(px(1200.), px(1000.)));
    shared.until(cx, "two tabs", |this| this.core_tabs().len() == 2);
    (shared, cx)
}

fn center(cx: &mut VisualTestContext, name: &'static str) -> gpui::Point<gpui::Pixels> {
    let bounds = cx.debug_bounds(name);
    bounds.unwrap_or_else(|| panic!("no {name}")).center()
}

/// The fills and the border inks painted over the whole of `name`.
fn painted(cx: &mut VisualTestContext, name: &'static str) -> (Vec<Background>, Vec<Hsla>) {
    let bounds = cx.debug_bounds(name);
    let bounds = bounds.unwrap_or_else(|| panic!("no {name}"));
    cx.update(|window, _| {
        let bounds = bounds.scale(window.scale_factor());
        let mut quads = window.painted_quads();
        quads.retain(|quad| quad.bounds == bounds);
        let fills = quads.iter().map(|quad| quad.background);
        let inks = quads.iter().map(|quad| quad.border_color);
        (
            fills.filter(|fill| !fill.is_transparent()).collect(),
            inks.filter(|ink| !ink.is_transparent()).collect(),
        )
    })
}

#[gpui::test]
fn issue_1766_a_tab_under_the_pointer_is_filled_to_its_edge(cx: &mut TestAppContext) {
    let (shared, cx) = two_tabs(cx, "tab-hover");
    let hover = Hsla::from(rgb(color::RAISED));
    let selected = Background::from(gpui::Rgba::from(tint::SELECTED));
    assert!(painted(cx, "shell-tab-1").0.is_empty());
    for name in ["shell-tab-1", "shell-tab-0"] {
        let at = center(cx, name);
        cx.simulate_mouse_move(at, None, Modifiers::none());
        cx.run_until_parked();
        crate::shell::shared_doc_rig::redraw(cx);
        assert_eq!(painted(cx, "shell-tab-0").0, [selected], "{name}");
        let (fills, inks) = painted(cx, "shell-tab-1");
        let on = name == "shell-tab-1";
        assert_eq!(fills, vec![hover.into(); usize::from(on)], "{name}");
        // The rule to its right is the tab's only border.
        assert!(!inks.is_empty() && inks.iter().all(|ink| *ink == hover));
    }
    drop(shared);
}

#[gpui::test]
fn issue_1399_a_middle_click_closes_the_tab_under_it(cx: &mut TestAppContext) {
    let (shared, cx) = two_tabs(cx, "tab-middle");
    let press = |cx: &mut VisualTestContext, name, button| {
        let at = center(cx, name);
        cx.simulate_mouse_down(at, button, Modifiers::none());
        cx.simulate_mouse_up(at, button, Modifiers::none());
        cx.run_until_parked();
    };
    press(cx, "shell-tab-body-0", MouseButton::Right);
    let live = |shared: &Shared| {
        let (probe, _) = shared
            .host
            .recorded(false)
            .unwrap_or_else(|e| panic!("probe: {e}"));
        let list = probe.core().list(false);
        let list = list.unwrap_or_else(|e| panic!("list: {e}")).terminals;
        list.into_iter()
            .map(|info| info.address)
            .collect::<Vec<_>>()
    };
    // The menu it opened lies over the tabs.
    shared.view.update(cx, |this, _| {
        assert!(this.shell.rename.tab_menu.take().is_some());
    });
    crate::shell::shared_doc_rig::redraw(cx);
    assert_eq!(
        live(&shared),
        ["t1", "t2"],
        "a secondary click closes nothing"
    );
    press(cx, "shell-tab-body-0", MouseButton::Left);
    press(cx, "shell-tab-body-1", MouseButton::Middle);
    // It asks first, as the × does (F25).
    crate::shell::shared_doc_rig::redraw(cx);
    assert_eq!(live(&shared), ["t1", "t2"], "closed without a question");
    press(cx, "close-ask-confirm", MouseButton::Left);
    shared.until(cx, "one tab", |this| this.row_tabs().len() == 1);
    shared.view.read_with(cx, |this, _| {
        let tabs = this.core_tabs();
        assert_eq!((tabs[0].id.as_str(), tabs[0].active), ("a", true));
    });
    assert_eq!(live(&shared), ["t1"]);
}

/// The tab's menu moves that tab, in use or not. With three tabs, a move of
/// the one in use would give another order.
#[gpui::test]
fn issue_1003_the_tab_menu_moves_its_tab(cx: &mut TestAppContext) {
    let row = |id, terminal| tab(id, "row", vec![block(terminal)]);
    let doc = json!({"spaces": [{"id": "sp1", "name": "One",
        "tabs": [row("a", "t1"), row("b", "t2"), row("c", "t3")]}]});
    let (shared, cx) = Shared::open(cx, "tab-move", doc, &["t1", "t2", "t3"]);
    cx.simulate_resize(size(px(1200.), px(1000.)));
    shared.until(cx, "three tabs", |this| this.core_tabs().len() == 3);
    for (tab, item, order) in [
        ("shell-tab-body-2", "shell-tab-menu-left", ["a", "c", "b"]),
        ("shell-tab-body-1", "shell-tab-menu-right", ["a", "b", "c"]),
    ] {
        let at = center(cx, tab);
        cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
        cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
        crate::shell::shared_doc_rig::redraw(cx);
        let at = center(cx, item);
        cx.simulate_click(at, Modifiers::none());
        shared.until(cx, item, |this| {
            let tabs = this.core_tabs();
            let ids = tabs.iter().map(|tab| tab.id.as_str());
            ids.eq(order) && tabs[0].active
        });
        let doc = shared.doc();
        for (place, id) in order.iter().enumerate() {
            assert_eq!(doc["spaces"][0]["tabs"][place]["id"], json!(id));
        }
    }
}

/// Reopen is off with the reason until something closed, then brings it
/// back as the tab in use.
#[gpui::test]
fn issue_1243_reopen_is_a_command_once_a_tab_closed(cx: &mut TestAppContext) {
    let (shared, cx) = two_tabs(cx, "tab-reopen");
    let row = |this: &Smoke| {
        let rows = crate::actions::catalog(&this.terminal).into_iter();
        let mut rows = rows.filter(|row| row.info.command == Command::ReopenClosedTab);
        let row = rows.next().unwrap_or_else(|| panic!("not in the catalog"));
        (row.available, row.reason)
    };
    shared.view.update(cx, |this, _| {
        assert_eq!(row(this), (false, Some("Nothing was closed here".into())));
        let generation = this.terminal.link.generation;
        this.core_tab_action("tab-reopen", generation, "b", true)
            .unwrap_or_else(|e| panic!("close: {e}"));
    });
    shared.until(cx, "one tab", |this| this.core_tabs().len() == 1);
    shared.view.update(cx, |this, _| {
        assert_eq!(row(this), (true, None));
        this.run_action(Command::ReopenClosedTab)
            .unwrap_or_else(|e| panic!("reopen: {e}"));
    });
    shared.until(cx, "b in use", |this| {
        let tabs = this.core_tabs();
        tabs.len() == 2 && tabs[1].id == "b" && tabs[1].active
    });
    shared
        .view
        .read_with(cx, |this, _| assert!(!row(this).0, "used up"));
}
