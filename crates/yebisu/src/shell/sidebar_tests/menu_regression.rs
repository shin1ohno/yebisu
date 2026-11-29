//! SH1-347 regressions: with the AGENTS menu on every input, a space row
//! and a tab still open their own menus by their own gestures, for the same
//! row, and the menus replace each other instead of stacking.
use super::agent_menu::{
    H1_ROW, H2_ROW, Input, click, close_menu, control, end_herdr2, herdr1, herdr2, long_press,
    menu, middle, send,
};
use crate::{app::Smoke, shell::sidebar::long_press::PressedRow};
use gpui::{
    Entity, Modifiers, MouseButton, TestAppContext, TouchPhase, VisualTestContext, point, px,
};

pub(super) fn space_menu(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Option<String> {
    view.read_with(cx, |this, _| {
        this.shell
            .sidebar
            .long_press
            .as_ref()
            .and_then(|menu| match &menu.row {
                PressedRow::Space { id, .. } => Some(id.clone()),
                _ => None,
            })
    })
}

pub(super) fn space_entries(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, |this, _| {
        format!(
            "{:?}",
            this.shell.sidebar.long_press.as_ref().map(|m| &m.entries)
        )
    })
}

pub(super) fn close_space_menu(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    view.update(cx, |this, cx| {
        this.shell.sidebar.long_press = None;
        cx.notify();
    });
    cx.run_until_parked();
}

/// R1: a Herdr 1 space row opens its menu by a long press, a secondary
/// click and a Control-click, with the same items before and after an
/// agent menu was open; each kind of menu closes the other.
#[gpui::test]
fn space_rows_keep_their_menu(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = herdr1(cx);
    let selector: &'static str = "sidebar-space-A-w2";
    let at = middle(cx, selector);
    long_press(cx, at, TouchPhase::Started);
    assert_eq!(space_menu(&view, cx).as_deref(), Some("w2"));
    let before = space_entries(&view, cx);
    close_space_menu(&view, cx);

    send(cx, H1_ROW, Input::Secondary);
    assert!(!menu(&view, cx).is_null());
    close_menu(&view, cx);
    for (what, press) in [
        ("long press", 0),
        ("secondary click", 1),
        ("Control-click", 2),
    ] {
        match press {
            0 => long_press(cx, at, TouchPhase::Started),
            1 => click(cx, at, MouseButton::Right, Modifiers::none()),
            _ => click(cx, at, MouseButton::Left, control()),
        }
        assert_eq!(space_menu(&view, cx).as_deref(), Some("w2"), "{what}");
        assert_eq!(space_entries(&view, cx), before, "{what}");
        assert!(menu(&view, cx).is_null(), "{what}: no agent menu");
        view.read_with(cx, |this, _| {
            assert!(this.terminal.navigating.is_none(), "{what}: no move");
        });
        close_space_menu(&view, cx);
    }
    // An agent menu closes an open space menu (drawn away from the AGENTS
    // row, so it covers nothing), and the other way round.
    view.update(cx, |this, cx| {
        this.sidebar_long_press(
            PressedRow::Space {
                host: "A".into(),
                id: "w2".into(),
                name: "w2".into(),
            },
            point(px(900.), px(40.)),
        );
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(space_menu(&view, cx).as_deref(), Some("w2"));
    send(cx, H1_ROW, Input::ControlClick);
    assert!(space_menu(&view, cx).is_none());
    assert!(!menu(&view, cx).is_null());
    view.update(cx, |this, _| {
        this.sidebar_long_press(
            PressedRow::Space {
                host: "A".into(),
                id: "w2".into(),
                name: "w2".into(),
            },
            point(px(40.), px(200.)),
        );
    });
    assert!(menu(&view, cx).is_null());
}

/// R1 on Herdr 2: a space row's secondary click still opens that row's
/// menu, not the agent's.
#[gpui::test]
fn herdr2_space_rows_keep_their_menu(cx: &mut TestAppContext) {
    let (view, _receipts, root, cx) = herdr2(cx, "space");
    send(cx, H2_ROW, Input::LongPress);
    close_menu(&view, cx);
    let selector: &'static str = "sidebar-core-space-pro-dev-yebisu";
    let at = middle(cx, selector);
    click(cx, at, MouseButton::Right, Modifiers::none());
    assert_eq!(space_menu(&view, cx).as_deref(), Some("yebisu"));
    assert!(menu(&view, cx).is_null());
    end_herdr2(&view, cx, &root);
}

fn tab_menu(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Option<String> {
    view.read_with(cx, |this, _| {
        this.shell.rename.tab_menu.as_ref().map(|m| m.id.clone())
    })
}

/// R2: a tab's long press still opens its tab menu, on Herdr 1 and after
/// an agent menu; an agent row's press opens no tab menu.
#[gpui::test]
fn tabs_keep_their_menu(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = herdr1(cx);
    send(cx, H1_ROW, Input::LongPress);
    assert!(tab_menu(&view, cx).is_none(), "an agent press is no tab's");
    close_menu(&view, cx);
    let tab = middle(cx, "shell-tab-body-0");
    long_press(cx, tab, TouchPhase::Started);
    let id = tab_menu(&view, cx);
    assert!(id.is_some(), "the tab's long press opens its menu");
    assert!(menu(&view, cx).is_null());
    assert!(cx.debug_bounds("shell-tab-menu").is_some());
}

/// R2 on Herdr 2: the tab's long press opens the tab menu for that tab.
#[gpui::test]
fn herdr2_tabs_keep_their_menu(cx: &mut TestAppContext) {
    let (view, _receipts, root, cx) = herdr2(cx, "tabs");
    send(cx, H2_ROW, Input::Secondary);
    close_menu(&view, cx);
    let first = view.read_with(cx, |this, _| this.core_tabs()[0].id.clone());
    let tab = middle(cx, "shell-tab-body-0");
    long_press(cx, tab, TouchPhase::Started);
    assert_eq!(tab_menu(&view, cx), Some(first));
    assert!(menu(&view, cx).is_null());
    end_herdr2(&view, cx, &root);
}
