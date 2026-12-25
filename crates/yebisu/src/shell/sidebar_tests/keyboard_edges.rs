//! Which keys belong to the sidebar's keyboard row (herdr-app issue 1824), and
//! which must reach the terminal.
use super::keyboard_cursor::{CURSOR, focus, keys, spaces};
use crate::{
    app::Smoke,
    shell::{
        inbox::tests as inbox,
        search::tests::{Receipts, requests, sent, terminal_at},
    },
};
use gpui::{
    Entity, EntityInputHandler as _, KeyDownEvent, Keystroke, Modifiers, TestAppContext,
    VisualTestContext, point, px, size,
};
use sheprd_client::protocol::AgentStatus;
use std::time::{Duration, Instant};

#[gpui::test]
fn the_same_key_leaves_and_its_repeats_change_nothing(cx: &mut TestAppContext) {
    let (view, receipts, cx) = terminal_at(cx, "A", 1200.);
    focus(&view, cx);
    let key = Keystroke::parse("cmd-shift-l").unwrap_or_else(|error| panic!("{error}"));
    cx.simulate_keystrokes("cmd-shift-l");
    for _ in 0..3 {
        cx.simulate_event(KeyDownEvent {
            keystroke: key.clone(),
            is_held: true,
            prefer_character_input: false,
        });
    }
    cx.run_until_parked();
    assert!(cx.debug_bounds(CURSOR).is_some(), "a held key is one press");
    cx.simulate_event(gpui::KeyUpEvent { keystroke: key });
    keys(&view, cx, "cmd-shift-l");
    assert!(cx.debug_bounds(CURSOR).is_none(), "the second press leaves");
    assert_eq!(sent(&view, &receipts, cx), Vec::<String>::new());
}

/// The key reaches the peer. After a resize the terminal takes none until the
/// peer's next frame, so it is pressed again; the sidebar would take each one.
fn reached(view: &Entity<Smoke>, receipts: &Receipts, cx: &mut VisualTestContext) {
    let end = Instant::now() + Duration::from_secs(10);
    let mut seen = Vec::new();
    while seen.is_empty() && Instant::now() < end {
        keys(view, cx, "down");
        seen = sent(view, receipts, cx);
    }
    assert!(!seen.is_empty(), "the terminal's key");
}

/// Without the list on screen there is no row to be on.
#[gpui::test]
fn a_hidden_list_takes_no_key(cx: &mut TestAppContext) {
    let (view, receipts, cx) = terminal_at(cx, "A", 1200.);
    focus(&view, cx);
    keys(&view, cx, "cmd-shift-l");
    view.update(cx, |this, cx| {
        this.actions.board_hidden = true;
        cx.notify();
    });
    cx.run_until_parked();
    reached(&view, &receipts, cx);
    keys(&view, cx, "cmd-shift-l");
    assert!(view.read_with(cx, |this, _| this.shell.sidebar.cursor.is_none()));
    // In a compact window the drawer has the list, and the tab list has not.
    view.update(cx, |this, _| this.actions.board_hidden = false);
    cx.simulate_resize(size(px(320.), px(834.)));
    cx.run_until_parked();
    let on = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        view.read_with(cx, |this, _| this.shell.sidebar.cursor.is_some())
    };
    keys(&view, cx, "cmd-shift-l");
    assert!(!on(&view, cx), "the drawer is closed");
    view.update(cx, |this, cx| {
        assert!(this.toggle_compact_sidebar());
        cx.notify();
    });
    cx.run_until_parked();
    keys(&view, cx, "cmd-shift-l");
    assert!(on(&view, cx) && cx.debug_bounds(CURSOR).is_some());
    view.update(cx, |this, cx| {
        this.toggle_compact_sidebar();
        cx.notify();
    });
    cx.run_until_parked();
    let _ = sent(&view, &receipts, cx);
    reached(&view, &receipts, cx);
}

/// A press anywhere, and text that no key press announced (the software
/// keyboard, dictation), take the keys back to the terminal.
#[gpui::test]
fn a_press_or_typed_text_leaves(cx: &mut TestAppContext) {
    let (view, receipts, cx) = terminal_at(cx, "A", 1200.);
    focus(&view, cx);
    keys(&view, cx, "cmd-shift-l");
    cx.simulate_click(point(px(800.), px(500.)), Modifiers::none());
    cx.run_until_parked();
    assert!(cx.debug_bounds(CURSOR).is_none(), "a press leaves");
    focus(&view, cx);
    let _ = sent(&view, &receipts, cx);
    keys(&view, cx, "cmd-shift-l");
    assert!(cx.debug_bounds(CURSOR).is_some());
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.replace_text_in_range(None, "ls", window, cx)
        });
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds(CURSOR).is_none(), "typed text leaves");
    keys(&view, cx, "enter");
    assert!(requests(&receipts).is_empty(), "Return opened no row");
}

/// Two rows whose host and space read the same when joined are two rows.
#[gpui::test]
fn rows_with_names_that_join_alike_are_told_apart(cx: &mut TestAppContext) {
    let (view, cx) = inbox::window(cx, 1200.);
    for host in ["a", "a-b"] {
        let idle = inbox::agent("w1:p1", "One", AgentStatus::Idle, 1);
        inbox::says(&view, cx, host, &[idle]);
    }
    view.update(cx, |this, cx| {
        for (host, id) in [("a", "b-w1"), ("a-b", "w1")] {
            let terminal = this.board.hidden.get_mut(host);
            let live = &mut terminal.unwrap_or_else(|| panic!("{host}")).live;
            let snap = live.snapshot.clone();
            let mut snap = (*snap.unwrap_or_else(|| panic!("snapshot"))).clone();
            snap.workspaces.truncate(1);
            snap.workspaces[0].workspace_id = id.into();
            snap.focused_workspace_id = None;
            live.snapshot = Some(std::sync::Arc::new(snap));
        }
        cx.notify();
    });
    cx.run_until_parked();
    view.update(cx, |this, cx| {
        this.toggle_sidebar_cursor()
            .unwrap_or_else(|error| panic!("{error}"));
        let down = Keystroke::parse("down").unwrap_or_else(|error| panic!("{error}"));
        let mut seen = vec![this.shell.sidebar.cursor.clone()];
        for _ in 0..3 {
            assert!(this.sidebar_cursor_key(&down, false, cx));
            let at = this.shell.sidebar.cursor.clone();
            assert!(!seen.contains(&at), "the row was visited: {at:?}");
            seen.push(at);
        }
    });
}

/// Coming back to the same row brings it into view again.
#[gpui::test]
fn the_row_is_in_view_each_time_the_mode_begins(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = terminal_at(cx, "A", 1200.);
    spaces(&view, cx);
    let bounds = |cx: &mut VisualTestContext, id: &'static str| {
        cx.debug_bounds(id).unwrap_or_else(|| panic!("{id}"))
    };
    keys(&view, cx, "cmd-shift-l escape");
    let list = bounds(cx, "shell-sidebar-list");
    cx.simulate_event(gpui::ScrollEvent {
        position: list.center(),
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-600.))),
        ..Default::default()
    });
    cx.run_until_parked();
    assert!(bounds(cx, "sidebar-space-A-w1").bottom() < list.top());
    keys(&view, cx, "cmd-shift-l");
    let row = bounds(cx, CURSOR);
    assert!(
        row.top() >= list.top() && row.bottom() <= list.bottom(),
        "{row:?} in {list:?}"
    );
}

/// An agent's row, which is drawn elsewhere than a space's, has the mark too.
#[gpui::test]
fn an_agents_row_has_the_mark(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = terminal_at(cx, "A", 1200.);
    focus(&view, cx);
    keys(&view, cx, &format!("cmd-shift-l{}", " down".repeat(20)));
    let last = ["sidebar-agent-A-w1:p1", "sidebar-agent-A-w2:p2"];
    let last = last.map(|row| cx.debug_bounds(row));
    let on = cx.debug_bounds(CURSOR);
    assert!(on.is_some() && last.contains(&on), "{on:?} in {last:?}");
}
