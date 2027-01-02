//! A tapped result opens as its sidebar row would, from the identity it was
//! drawn with; the panel closes only if the target opened (issue AC16 to
//! AC20).
use super::*;
use crate::shell::{
    herdr2_frame::CoreStatus,
    search::{UNAVAILABLE, results},
    sidebar::view::SidebarTap,
};
use results::{CoreTarget, RowTarget, SearchItem};

fn items(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Vec<SearchItem> {
    view.update(cx, |this, _| {
        let query = this.sidebar_filter().to_owned();
        let sections = results::build(this, &query).sections;
        sections.into_iter().flat_map(|s| s.items).collect()
    })
}

fn select(view: &Entity<Smoke>, cx: &mut VisualTestContext, target: &RowTarget) {
    view.update_in(cx, |this, window, cx| {
        this.open_search_row(target, window, cx)
    });
    cx.run_until_parked();
}

fn message(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Option<&'static str> {
    view.read_with(cx, |this, _| {
        this.shell.search.session.as_ref().and_then(|s| s.message)
    })
}

/// Waits until the board moved to `pane`, the input follows it and is
/// ready. Harness: the private peer's frame after a focus change does not
/// keep the size the view asked for, so the size is forgotten here.
fn moved_to(view: &Entity<Smoke>, cx: &mut VisualTestContext, pane: &str) {
    wait(
        view,
        cx,
        "the board did not move to the selected row",
        |this| {
            let live = &this.terminal.live;
            this.terminal.navigating.is_none()
                && crate::board::snapshot(live)
                    .is_some_and(|s| s.focused_pane_id.as_deref() == Some(pane))
                && crate::terminal_input::destination(live, this.terminal.link.generation)
                    .is_some_and(|d| d.target == crate::terminal::InputTarget::Pane(pane.into()))
        },
    );
    view.update(cx, |this, cx| {
        this.terminal.size = None;
        cx.notify();
    });
    wait(
        view,
        cx,
        "the moved pane's input did not become ready",
        |this| this.terminal.at_size() && this.terminal.size.is_some(),
    );
}

/// A tap on a Herdr 1 space: the space opens, the panel closes, the filter
/// stays, and the next key reaches the pane the space focused, once.
#[gpui::test]
fn select_h1_space(cx: &mut TestAppContext) {
    let (view, receipts, cx) = terminal(cx);
    opened(&view, cx);
    type_text(&view, cx, "second");
    tap(cx, "search-row-second");
    let asked = requests(&receipts);
    assert!(
        asked.iter().any(|r| r.starts_with("\"workspace.focus\"")),
        "no workspace.focus request: {asked:?}"
    );
    assert!(!is_open(&view, cx), "the panel stayed");
    // Typed before the host answers: it waits for the terminal asked for.
    type_text(&view, cx, "e");
    moved_to(&view, cx, "w2:p2");
    assert_eq!(
        filter(&view, cx),
        "second",
        "the selection cleared the filter"
    );
    type_text(&view, cx, "x");
    assert_eq!(
        sent(&view, &receipts, cx),
        ["w2:p2: TextCommit(\"e\")", "w2:p2: TextCommit(\"x\")"]
    );
}

/// A Herdr 1 agent on the same host, another pane: the row, the shown
/// target and the pane that receives the next key agree; the old pane
/// receives nothing (issue AC17).
#[gpui::test]
fn select_h1_agent_on_the_same_host(cx: &mut TestAppContext) {
    let (view, receipts, cx) = terminal(cx);
    opened(&view, cx);
    let row = items(&view, cx)
        .into_iter()
        .find(|item| item.accessibility_label.contains("pane w2:p2"))
        .unwrap_or_else(|| panic!("fixture: the agent is a result"));
    select(&view, cx, &row.target);
    let asked = requests(&receipts);
    assert!(
        asked.iter().any(|r| r.starts_with("\"pane.focus\"")),
        "no pane.focus request: {asked:?}"
    );
    assert!(!is_open(&view, cx));
    moved_to(&view, cx, "w2:p2");
    typed_once(&view, &receipts, cx, "w2:p2", "y");
}

/// A space of another host: that host's terminal takes the next key; the
/// host that was on screen receives nothing.
#[gpui::test]
fn select_h1_space_on_another_host(cx: &mut TestAppContext) {
    let (view, receipts_a, cx) = terminal_at(cx, "A", 1200.);
    let receipts_b = connect(&view, cx, "B");
    opened(&view, cx);
    let row = items(&view, cx)
        .into_iter()
        .find(|item| item.title == "second" && item.detail.starts_with("A "))
        .unwrap_or_else(|| panic!("fixture: host A's space is a result"));
    select(&view, cx, &row.target);
    assert!(!is_open(&view, cx), "the row did not open");
    wait(&view, cx, "host A is on screen", |this| {
        this.terminal.reconnect.target == "A"
    });
    moved_to(&view, cx, "w2:p2");
    type_text(&view, cx, "x");
    assert_eq!(sent(&view, &receipts_a, cx), ["w2:p2: TextCommit(\"x\")"]);
    assert!(
        sent(&view, &receipts_b, cx).is_empty(),
        "the old host received input"
    );
}

/// A Herdr 2 session row goes to `open_herdr2_row` with the identity it was
/// drawn with; a row drawn before a reconnect is refused and the panel stays.
#[gpui::test]
fn select_h2_space_and_agent(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(1000.)));
    let session = crate::core::Session::start(
        "search-fixture".into(),
        1,
        std::sync::Arc::new(std::sync::Mutex::new(crate::live::Live::default())),
        || Err(crate::Error::Ssh("fixture: never connects".into())),
        None,
        crate::shell::single_pane::Mailbox::detached(),
    )
    .unwrap_or_else(|e| panic!("session: {e}"));
    session.statuses_mailbox().publish(vec![CoreStatus {
        address: "t2".into(),
        status: serde_json::from_value(serde_json::json!({
            "app": "claude", "state": "idle", "title": "agent t2",
        }))
        .ok(),
    }]);
    view.update(cx, |this, cx| {
        this.terminal = crate::terminal_view::TerminalView {
            core_mode: true,
            core: Some(session),
            ..Default::default()
        };
        this.terminal.reconnect.target = "pro-dev".into();
        this.terminal.live.connected = true;
        this.terminal.open = true;
        cx.notify();
    });
    cx.run_until_parked();
    opened(&view, cx);
    let rows = items(&view, cx);
    let space = rows
        .iter()
        .find(|item| {
            matches!(
                item.target,
                RowTarget::Herdr2 {
                    row: CoreTarget::Space(_),
                    ..
                }
            )
        })
        .unwrap_or_else(|| panic!("fixture: a Herdr 2 session row: {rows:?}"));
    assert!(
        rows.iter().any(|item| matches!(
            &item.target,
            RowTarget::Herdr2 { row: CoreTarget::Agent(pane), host, .. }
                if pane == "t2" && host == "pro-dev"
        )),
        "the Herdr 2 agent is not a result with its drawn identity: {rows:?}"
    );
    // Drawn before a reconnect: refused, the panel stays with a message.
    view.update(cx, |this, _| this.terminal.link.generation += 1);
    select(&view, cx, &space.target);
    assert!(is_open(&view, cx), "a stale Herdr 2 row opened");
    assert_eq!(message(&view, cx), Some(UNAVAILABLE));
    // Drawn on this connection: it opens and the panel closes.
    view.update(cx, |this, _| this.terminal.link.generation -= 1);
    select(&view, cx, &space.target);
    assert!(!is_open(&view, cx));
}

/// A row that can no longer open (its host reconnected, disconnected, or
/// its space is gone): the panel stays with the same query and a message
/// until the query changes, and the terminal receives nothing.
#[gpui::test]
fn failed_open_keeps_panel_with_message(cx: &mut TestAppContext) {
    type Break = fn(&mut Smoke, &mut RowTarget);
    let cases: [(&str, Break); 3] = [
        ("generation", |this, _| this.terminal.link.generation += 1),
        ("disconnected", |this, _| {
            if let Ok(mut live) = this.terminal.link.inbox.try_lock() {
                live.connected = false;
            }
        }),
        ("gone space", |this, target| {
            *target = RowTarget::Herdr1(SidebarTap::Space {
                host: "A".into(),
                id: "gone".into(),
                boot: "boot-v1".into(),
                generation: this.terminal.link.generation,
            });
        }),
    ];
    for (name, broken) in cases {
        let (view, receipts, cx) = terminal(cx);
        opened(&view, cx);
        type_text(&view, cx, "second");
        let mut row = items(&view, cx)
            .into_iter()
            .find(|item| item.title == "second")
            .unwrap_or_else(|| panic!("fixture: the space is a result"));
        let before = status(&view, cx);
        view.update(cx, |this, _| broken(this, &mut row.target));
        select(&view, cx, &row.target);
        assert!(is_open(&view, cx), "{name}: the panel closed");
        assert_eq!(message(&view, cx), Some(UNAVAILABLE), "{name}");
        assert_eq!(filter(&view, cx), "second", "{name}: the query changed");
        assert_eq!(status(&view, cx), before, "{name}: the status line changed");
        type_text(&view, cx, "s");
        assert_eq!(message(&view, cx), None, "{name}: the message stayed");
        assert!(
            sent(&view, &receipts, cx).is_empty(),
            "{name}: input was sent"
        );
        assert!(
            !requests(&receipts).iter().any(|r| r.contains("focus")),
            "{name}: a navigation was sent"
        );
    }
}

/// A failure known only after the navigation was sent keeps today's status
/// display and never opens the panel again.
#[gpui::test]
fn post_send_failure_does_not_reopen(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = terminal(cx);
    opened(&view, cx);
    tap(cx, "search-row-second");
    view.update(cx, |this, cx| {
        this.terminal.live.status = "Navigation failed".into();
        cx.notify();
    });
    for _ in 0..5 {
        view.update(cx, |this, cx| this.poll_terminal(cx));
        cx.run_until_parked();
    }
    assert!(!is_open(&view, cx), "the panel opened again");
}

/// Control for the selection tests: the same navigation from a plain
/// sidebar tap (no search) lets the next key reach the new pane once.
#[gpui::test]
fn control_sidebar_tap_then_key_reaches_the_pane(cx: &mut TestAppContext) {
    tap_then_key(cx, false);
}

/// The same while the reader applies a publication, as it happened in CI.
#[gpui::test]
fn control_sidebar_tap_with_a_busy_reader_reaches_the_pane(cx: &mut TestAppContext) {
    tap_then_key(cx, true);
}

fn tap_then_key(cx: &mut TestAppContext, busy: bool) {
    let (view, receipts, cx) = terminal(cx);
    let inbox = view.read_with(cx, |this, _| this.terminal.link.inbox.clone());
    let reader = busy.then(|| inbox.lock().unwrap_or_else(|e| panic!("reader: {e}")));
    view.update(cx, |this, _| {
        let tap = SidebarTap::Space {
            host: "A".into(),
            id: "w2".into(),
            boot: "boot-v1".into(),
            generation: this.terminal.link.generation,
        };
        if let Err(error) = this.sidebar_tap(tap) {
            panic!("fixture: the tap navigates: {error}");
        }
    });
    drop(reader);
    moved_to(&view, cx, "w2:p2");
    typed_once(&view, &receipts, cx, "w2:p2", "x");
}
