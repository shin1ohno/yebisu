//! What counts as in front of the person, over layouts, menus and session
//! switches, and which updates and choices reach the rows.
use super::core::report;
use super::*;
use crate::shell::{
    search::tests as peer,
    sidebar::tests::agent_menu::{self, H1_ROW, H2_ROW, Input, OPEN, end_herdr2, herdr2},
};
use serde_json::json;
use std::time::{Duration, Instant};

fn viewed(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> usize {
    view.update(cx, |this, _| {
        this.shell.inbox.note_window(true);
        this.viewed_agents().len()
    })
}

/// As `viewed`, once the terminal's frame is there: a new size takes one.
fn in_front(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> bool {
    let end = Instant::now() + Duration::from_secs(5);
    while viewed(view, cx) == 0 && Instant::now() < end {
        view.update(cx, |this, cx| this.poll_terminal(cx));
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
    viewed(view, cx) > 0
}

/// The drawer of a forced rail, then the window becomes compact.
#[gpui::test]
fn a_drawer_left_open_does_not_stop_reading_in_a_compact_window(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = peer::terminal_at(cx, "A", 420.);
    tick(&view, cx);
    assert!(in_front(&view, cx), "seen before");
    tap(cx, "rail-inbox");
    assert!(cx.debug_bounds("inbox-drawer").is_some());
    cx.simulate_resize(size(px(320.), px(1000.)));
    tick(&view, cx);
    assert!(
        cx.debug_bounds("inbox-drawer").is_none(),
        "not drawn when compact"
    );
    assert!(in_front(&view, cx), "the terminal is in front");
}

/// The compact drawer, then the window becomes wide.
#[gpui::test]
fn a_compact_drawer_left_open_does_not_stop_reading_when_wide(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = peer::terminal_at(cx, "A", 320.);
    tick(&view, cx);
    tap(cx, "shell-compact-menu");
    cx.simulate_resize(size(px(1200.), px(1000.)));
    tick(&view, cx);
    assert!(in_front(&view, cx));
}

/// Open in the row's menu shows the agent, as a tap on its row does.
#[gpui::test]
fn open_in_a_herdr2_menu_closes_the_drawer(cx: &mut TestAppContext) {
    let (view, _receipts, root, cx) = herdr2(cx, "inbox-review-menu");
    tick(&view, cx);
    cx.simulate_resize(size(px(420.), px(1000.)));
    tick(&view, cx);
    tap(cx, "rail-inbox");
    agent_menu::send(cx, H2_ROW, Input::LongPress);
    tap(cx, OPEN);
    let open = cx.debug_bounds("inbox-drawer").is_some();
    end_herdr2(&view, cx, &root);
    assert!(!open, "the drawer still covers the agent");
}

#[gpui::test]
fn open_in_a_herdr1_menu_closes_the_drawer(cx: &mut TestAppContext) {
    let (view, receipts, cx) = peer::terminal_at(cx, "A", 420.);
    tick(&view, cx);
    tap(cx, "rail-inbox");
    peer::requests(&receipts);
    agent_menu::send(cx, H1_ROW, Input::LongPress);
    tap(cx, OPEN);
    let requests = peer::requests(&receipts);
    assert!(requests.iter().any(|r| r.contains("w1:p1")), "{requests:?}");
    assert!(cx.debug_bounds("inbox-drawer").is_none());
}

/// The compact drawer (the base commit has the same list handler).
#[gpui::test]
fn open_in_a_menu_closes_the_compact_drawer(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = peer::terminal_at(cx, "A", 320.);
    tick(&view, cx);
    tap(cx, "shell-compact-menu");
    agent_menu::send(cx, H1_ROW, Input::LongPress);
    tap(cx, OPEN);
    assert!(cx.debug_bounds("shell-compact-sidebar").is_none());
}

fn focus_t2(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    view.update(cx, |this, _| {
        this.terminal.open = true;
        this.try_core_command(crate::core::Command::FocusAddress("t2".into()))
            .unwrap_or_else(|error| panic!("{error}"));
    });
    agent_menu::wait_for(view, cx, "t2 focused", |this| {
        agent_menu::focused(this).as_deref() == Some("t2")
    });
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
}

/// A finish in front of the person is read on Herdr 2 too.
#[gpui::test]
fn a_herdr2_agent_in_front_is_never_unread(cx: &mut TestAppContext) {
    let (view, _receipts, root, cx) = herdr2(cx, "inbox-review-front");
    focus_t2(&view, cx);
    view.update(cx, |this, _| this.shell.inbox.note_window(true));
    tick(&view, cx);
    report(
        &view,
        cx,
        json!({"app": "claude", "state": "done", "title": "agent t2"}),
    );
    let rows = rows(&view, cx);
    let seen = view.read_with(cx, |this, _| {
        let t = &this.terminal;
        (
            this.viewed_agents(),
            this.shell.inbox.window_active,
            this.notifications.active,
            t.live.connected,
            t.reconnect.suspended,
            t.coherent_frame().is_some(),
        )
    });
    end_herdr2(&view, cx, &root);
    assert_eq!(rows, ["Idle: agent t2"], "in front: {seen:?}");
}

/// The shown session becomes `name`, as `connect_core_target` does it.
fn switch(view: &Entity<Smoke>, cx: &mut VisualTestContext, name: &str, root: &std::path::Path) {
    let (backend, receipts) =
        crate::core_mock::recorded(false).unwrap_or_else(|error| panic!("mock core: {error}"));
    std::mem::forget(receipts);
    let start = root.to_path_buf();
    view.update(cx, |this, _| {
        let target = || crate::core::SessionTarget {
            host: "pro-dev".into(),
            name: name.into(),
            focus: None,
            expected_core_id: None,
            initial_doc_selection: None,
        };
        let old = this.terminal.core.take();
        let discovery = old
            .unwrap_or_else(|| panic!("core"))
            .retire_for_switch(&target());
        let generation = this.terminal.link.reset_for_core();
        this.terminal.live = Live::default();
        this.terminal.core = Some(
            crate::core::Session::start_named(
                target(),
                generation,
                this.terminal.link.inbox.clone(),
                move || Ok(backend),
                Some(start),
                crate::shell::single_pane::Mailbox::detached(),
                discovery,
            )
            .unwrap_or_else(|error| panic!("{error}")),
        );
    });
    agent_menu::wait_for(view, cx, "connected", |this| this.terminal.live.connected);
}

/// What the 5 s discovery poll says of t2 in `yebisu`.
fn discovered(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    root: &std::path::Path,
    state: &str,
    turn: u64,
) {
    let line = json!(["yebisu", ["c0ffee", [{"address": "t2", "state": "live", "turn": turn,
        "status": {"app": "claude", "state": state, "title": "agent t2"}}]]]);
    view.update(cx, |this, cx| {
        let core = this.terminal.core.as_ref();
        core.unwrap_or_else(|| panic!("core"))
            .publish_discovery(Some(root), "pro-dev", line.to_string().as_bytes())
            .unwrap_or_else(|error| panic!("{error}"));
        this.note_inbox_update();
        this.poll_inbox(cx);
    });
    cx.run_until_parked();
}

fn own(view: &Entity<Smoke>, cx: &mut VisualTestContext, state: &str) {
    report(
        view,
        cx,
        json!({"app": "claude", "state": state, "title": "agent t2"}),
    );
}

/// The switch happens before the poll that lists the finish.
#[gpui::test]
fn a_watched_finish_stays_read_after_a_switch_with_an_old_list(cx: &mut TestAppContext) {
    let (view, _receipts, root, cx) = herdr2(cx, "inbox-review-stale");
    focus_t2(&view, cx);
    view.update(cx, |this, _| this.shell.inbox.note_window(true));
    discovered(&view, cx, &root, "working", 4);
    own(&view, cx, "working");
    own(&view, cx, "done");
    assert_eq!(rows(&view, cx), ["Idle: agent t2"], "watched");
    switch(&view, cx, "other", &root);
    tick(&view, cx);
    let old = rows(&view, cx);
    discovered(&view, cx, &root, "done", 5);
    let new = rows(&view, cx);
    end_herdr2(&view, cx, &root);
    assert_eq!(
        (old, new),
        (
            vec!["Idle: agent t2".to_owned()],
            vec!["Idle: agent t2".to_owned()]
        )
    );
}

/// The poll has the finish already; only an older visit left a mark.
#[gpui::test]
fn a_watched_finish_stays_read_after_two_switches(cx: &mut TestAppContext) {
    let (view, _receipts, root, cx) = herdr2(cx, "inbox-review-mark");
    discovered(&view, cx, &root, "done", 4);
    switch(&view, cx, "other", &root);
    tick(&view, cx);
    discovered(&view, cx, &root, "done", 4);
    let first = rows(&view, cx);
    assert_eq!(first, ["Done: agent t2*"], "nobody watched that one");
    switch(&view, cx, "yebisu", &root);
    focus_t2(&view, cx);
    view.update(cx, |this, _| this.shell.inbox.note_window(true));
    own(&view, cx, "working");
    own(&view, cx, "done");
    let watched = rows(&view, cx);
    discovered(&view, cx, &root, "done", 5);
    switch(&view, cx, "other", &root);
    tick(&view, cx);
    let last = rows(&view, cx);
    end_herdr2(&view, cx, &root);
    assert_eq!(watched, ["Idle: agent t2"]);
    assert_eq!(last, watched);
}

/// An unread agent of another session keeps its dot when that session does
/// not answer one poll.
#[gpui::test]
fn a_dot_survives_a_poll_without_an_answer(cx: &mut TestAppContext) {
    let (view, _receipts, root, cx) = herdr2(cx, "inbox-review-poll");
    discovered(&view, cx, &root, "working", 4);
    switch(&view, cx, "other", &root);
    tick(&view, cx);
    discovered(&view, cx, &root, "done", 5);
    let before = rows(&view, cx);
    view.update(cx, |this, cx| {
        let core = this.terminal.core.as_ref();
        core.unwrap_or_else(|| panic!("core"))
            .publish_discovery(Some(&root), "pro-dev", br#"["yebisu","unknown"]"#)
            .unwrap_or_else(|error| panic!("{error}"));
        this.note_inbox_update();
        this.poll_inbox(cx);
    });
    discovered(&view, cx, &root, "done", 5);
    let after = rows(&view, cx);
    end_herdr2(&view, cx, &root);
    assert_eq!(before, ["Done: agent t2*"]);
    assert_eq!(after, before);
}

/// The search panel lies over the terminal: nothing behind it is seen.
#[gpui::test]
fn nothing_is_read_behind_the_search_panel(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = peer::terminal_at(cx, "A", 320.);
    tick(&view, cx);
    let _fake = peer::install_fake(&view, cx);
    view.update_in(cx, |this, window, cx| {
        let anchor = this.search_anchor(gpui::point(px(10.), px(10.)));
        this.open_sidebar_search(anchor, window, cx);
    });
    cx.run_until_parked();
    assert!(view.read_with(cx, |this, _| this.search_open()));
    assert_eq!(viewed(&view, cx), 0);
}

/// GPUI's own window state counts, and an update that only the reader brought
/// is read at the next tick.
#[gpui::test]
fn a_real_window_and_a_real_reader_reach_the_model(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = peer::terminal(cx);
    cx.update(|window, _| window.activate_window());
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    tick(&view, cx);
    assert!(view.read_with(cx, |this, _| !this.viewed_agents().is_empty()));
    cx.deactivate_window();
    assert!(view.read_with(cx, |this, _| this.viewed_agents().is_empty()));

    let before = rows(&view, cx);
    view.update(cx, |this, _| {
        let mut live = this
            .terminal
            .link
            .inbox
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let snap = live.snapshot.clone().unwrap_or_else(|| panic!("snapshot"));
        let mut snap = (*snap).clone();
        snap.agents[0].agent_status = AgentStatus::Working;
        live.snapshot = Some(Arc::new(snap));
        live.dirty = true;
    });
    view.update(cx, |this, cx| this.poll_terminal(cx));
    tick(&view, cx);
    let after = rows(&view, cx);
    assert_ne!(after, before);
    assert!(
        after.iter().any(|row| row.starts_with("Working")),
        "{after:?}"
    );
}

/// A pinned agent leads its group, then the saved Hosts order; the filter
/// leaves its matches only; the rail's agents have the dot too.
#[gpui::test]
fn pins_hosts_and_the_filter_order_the_rows(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, 1200.);
    view.update(cx, |this, _| {
        this.shell.sidebar.host_order = vec!["b".into(), "a".into()]
    });
    says(
        &view,
        cx,
        "a",
        &[
            agent("w1:p1", "One", AgentStatus::Idle, 1),
            agent("w1:p2", "Two", AgentStatus::Idle, 1),
        ],
    );
    says(
        &view,
        cx,
        "b",
        &[
            agent("w1:p1", "Bee", AgentStatus::Done, 1),
            agent("w1:p2", "Cat", AgentStatus::Idle, 1),
        ],
    );
    assert_eq!(
        rows(&view, cx),
        ["Done: Bee*", "Idle: Cat", "Idle: One", "Idle: Two"]
    );
    let two = id("a", HerdrKind::Herdr1, "w1:p2");
    view.update(cx, |this, cx| {
        let generation = this.board.hidden.get("a").map_or(0, |t| t.link.generation);
        this.toggle_sidebar_agent_pin(two, "boot-v1", generation, cx)
            .unwrap_or_else(|error| panic!("{error}"));
    });
    assert_eq!(
        rows(&view, cx),
        ["Done: Bee*", "Idle: Two", "Idle: Cat", "Idle: One"]
    );
    show_inbox(&view, cx);
    view.update(cx, |this, cx| {
        this.set_sidebar_filter("cat");
        cx.notify();
    });
    cx.run_until_parked();
    let all = [
        "sidebar-agent-a-w1:p1",
        "sidebar-agent-a-w1:p2",
        "sidebar-agent-b-w1:p1",
        "sidebar-agent-b-w1:p2",
    ];
    assert_eq!(painted(cx, &all), [all[3]]);
    view.update(cx, |this, cx| {
        this.actions.board_hidden = true;
        cx.notify();
    });
    cx.run_until_parked();
    let dots = (0..12)
        .filter(|n| {
            let id: &'static str = Box::leak(format!("rail-item-{n}-unread").into_boxed_str());
            cx.debug_bounds(id).is_some()
        })
        .count();
    assert_eq!(dots, 1);
}
