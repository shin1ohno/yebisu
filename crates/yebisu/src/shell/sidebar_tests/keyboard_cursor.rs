//! herdr-app issue 1824: the keyboard goes through the sidebar and its row
//! can be told from the current one.
use crate::{
    app::Smoke,
    shell::search::tests::{requests, sent, terminal_at},
};
use gpui::{Bounds, Entity, Pixels, TestAppContext, VisualTestContext, px, size};
use std::sync::Arc;

pub(super) const CURSOR: &str = "sidebar-cursor";

pub(super) fn keys(view: &Entity<Smoke>, cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    // The row is brought into view after it was painted.
    for _ in 0..3 {
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
    }
}

pub(super) fn focus(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.activate_window();
        view.update(cx, |this, cx| this.terminal_focus.focus(window, cx));
    });
    cx.run_until_parked();
}

fn bounds(cx: &mut VisualTestContext, id: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(id)
        .unwrap_or_else(|| panic!("{id} is not painted"))
}

/// Host A with 20 spaces, the first one current, in a low window.
pub(super) fn spaces(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    cx.simulate_resize(size(px(1200.), px(600.)));
    cx.update(|window, cx| {
        window.activate_window();
        view.update(cx, |this, cx| {
            let snap = this.terminal.live.snapshot.clone();
            let mut snap = (*snap.unwrap_or_else(|| panic!("snapshot"))).clone();
            let first = snap.workspaces[0].clone();
            snap.workspaces = (1..=20)
                .map(|n| {
                    let mut space = first.clone();
                    space.workspace_id = format!("w{n}");
                    space.number = n;
                    space.worktree = None;
                    space
                })
                .collect();
            snap.focused_workspace_id = Some("w1".into());
            this.terminal.live.snapshot = Some(Arc::new(snap));
            this.terminal_focus.focus(window, cx);
            cx.notify();
        });
    });
    cx.run_until_parked();
}

#[gpui::test]
fn issue_1824_the_keys_row_has_its_own_mark_and_stays_in_view(cx: &mut TestAppContext) {
    let (view, receipts, cx) = terminal_at(cx, "A", 1200.);
    spaces(&view, cx);
    assert!(cx.debug_bounds(CURSOR).is_none());
    keys(&view, cx, "cmd-shift-l");
    assert_eq!(bounds(cx, CURSOR), bounds(cx, "sidebar-space-A-w1"));
    keys(&view, cx, &["down"; 15].join(" "));
    let row = bounds(cx, CURSOR);
    assert_eq!(row, bounds(cx, "sidebar-space-A-w16"));
    let list = bounds(cx, "shell-sidebar-list");
    assert!(
        row.top() >= list.top() && row.bottom() <= list.bottom(),
        "{row:?} in {list:?}"
    );
    let current = view.update(cx, |this, _| {
        let rows = this.sidebar_rows("").hosts;
        let current = rows[0].spaces.iter().find(|space| space.current);
        current.map(|space| space.id.clone())
    });
    assert_eq!(current.as_deref(), Some("w1"), "nothing was opened");
    keys(&view, cx, "escape");
    assert!(cx.debug_bounds(CURSOR).is_none());
    assert_eq!(sent(&view, &receipts, cx), Vec::<String>::new());
    // The terminal has its keys again.
    keys(&view, cx, "escape");
    assert_eq!(sent(&view, &receipts, cx).len(), 1);
}

#[gpui::test]
fn issue_1824_return_opens_the_row_and_other_keys_leave(cx: &mut TestAppContext) {
    let (view, receipts, cx) = terminal_at(cx, "A", 1200.);
    focus(&view, cx);
    keys(&view, cx, "cmd-shift-l down");
    assert_eq!(bounds(cx, CURSOR), bounds(cx, "sidebar-space-A-w2"));
    keys(&view, cx, "enter");
    assert!(cx.debug_bounds(CURSOR).is_none());
    let asked = requests(&receipts);
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(asked[0].contains("w2"), "{asked:?}");
    // The row goes with its host's connection, and the mode with it.
    view.update(cx, |this, _| this.terminal.navigating = None);
    keys(&view, cx, "cmd-shift-l");
    assert!(cx.debug_bounds(CURSOR).is_some());
    view.update(cx, |this, cx| {
        this.terminal.live.connected = false;
        cx.notify();
    });
    cx.run_until_parked();
    view.read_with(cx, |this, _| {
        assert!(this.shell.sidebar.cursor.is_none());
    });
}
