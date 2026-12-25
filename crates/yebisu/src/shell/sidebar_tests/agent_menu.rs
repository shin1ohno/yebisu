//! SH1-347: an AGENTS row's menu opens on a long press, a secondary click
//! (a trackpad's two-finger tap) and a Control-click, on Herdr 1 and Herdr 2
//! rows. Herdr 1 lists Open, Pin, Rename… and Send Esc; Herdr 2 lists the same
//! without Rename…, and its Open focuses the agent through the row's own
//! Herdr 2 route.
//!
//! Every input is a real event at the painted row (GPUI's hit test), and
//! what the receiving side got is read from the private peers.
use crate::{
    app::Smoke,
    core::{Session, SessionTarget},
    shell::{herdr2_frame::CoreStatus, search::tests::Receipts, single_pane::Mailbox},
};
use gpui::{
    Entity, LongPressEvent, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point,
    TestAppContext, TouchPhase, VisualTestContext, px, size,
};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// The Herdr 1 peer's agent row (fixture pane `w1:p1` on host `A`).
pub(crate) const H1_ROW: &str = "sidebar-agent-A-w1:p1";
/// The Herdr 2 mock's agent row: `t2` of the session `yebisu`.
pub(crate) const H2_ROW: &str = r"sidebar-core-agent-pro-dev-yebisu\u{0}t2";
pub(crate) const OPEN: &str = "sidebar-agent-open";
pub(crate) const PIN: &str = "sidebar-agent-pin";
pub(crate) const RENAME: &str = "sidebar-agent-rename";
pub(crate) const ESC: &str = "sidebar-agent-esc";
pub(crate) const READ: &str = "sidebar-agent-read";

/// The three inputs that open a row's menu.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Input {
    LongPress,
    Secondary,
    ControlClick,
}

pub(crate) const INPUTS: [Input; 3] = [Input::LongPress, Input::Secondary, Input::ControlClick];

pub(crate) fn middle(cx: &mut VisualTestContext, selector: &'static str) -> Point<Pixels> {
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not painted"))
        .center()
}

pub(crate) fn click(
    cx: &mut VisualTestContext,
    at: Point<Pixels>,
    button: MouseButton,
    modifiers: Modifiers,
) {
    cx.simulate_event(MouseDownEvent {
        button,
        position: at,
        modifiers,
        click_count: 1,
        first_mouse: false,
    });
    cx.simulate_event(MouseUpEvent {
        button,
        position: at,
        modifiers,
        click_count: 1,
    });
    cx.run_until_parked();
}

pub(crate) fn long_press(cx: &mut VisualTestContext, at: Point<Pixels>, phase: TouchPhase) {
    cx.simulate_event(LongPressEvent {
        start_position: at,
        position: at,
        phase,
    });
    cx.run_until_parked();
}

pub(crate) fn control() -> Modifiers {
    Modifiers {
        control: true,
        ..Modifiers::none()
    }
}

/// Sends `input` to the middle of `row`.
pub(crate) fn send(cx: &mut VisualTestContext, row: &'static str, input: Input) {
    let at = middle(cx, row);
    match input {
        Input::LongPress => long_press(cx, at, TouchPhase::Started),
        Input::Secondary => click(cx, at, MouseButton::Right, Modifiers::none()),
        Input::ControlClick => click(cx, at, MouseButton::Left, control()),
    }
}

/// The open agent menu as `qa.state` publishes it, or null.
pub(crate) fn menu(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Value {
    view.read_with(cx, |this, _| this.qa_agent_menu_field())
}

/// The painted agent-menu items, top to bottom.
pub(crate) fn drawn(cx: &mut VisualTestContext) -> Vec<&'static str> {
    let mut items = [OPEN, PIN, RENAME, READ, ESC]
        .into_iter()
        .filter_map(|id| cx.debug_bounds(id).map(|b| (b.origin.y, id)))
        .collect::<Vec<_>>();
    items.sort_by(|a, b| f32::from(a.0).total_cmp(&f32::from(b.0)));
    items.into_iter().map(|(_, id)| id).collect()
}

/// Closes an open agent menu and draws again.
pub(crate) fn close_menu(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    view.update(cx, |this, cx| {
        this.shell.sidebar.agent_menu = None;
        cx.notify();
    });
    cx.run_until_parked();
}

/// Draws a few frames, so the sidebar rows are painted.
pub(crate) fn settle(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    for _ in 0..3 {
        view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            cx.notify();
        });
        cx.run_until_parked();
    }
}

/// The Herdr 1 peer's endpoint requests and pane input since the last call.
pub(crate) fn h1_received(
    view: &Entity<Smoke>,
    receipts: &Receipts,
    cx: &mut VisualTestContext,
) -> Vec<String> {
    use sheprd_client::protocol::ClientMessage;
    for _ in 0..5 {
        view.update(cx, |this, cx| this.poll_terminal(cx));
        cx.run_until_parked();
    }
    let mut seen = Vec::new();
    while let Ok(message) = receipts.recv_timeout(Duration::from_millis(50)) {
        match message {
            ClientMessage::ClientShellEndpointRequest { request, .. } => {
                let value: Value =
                    serde_json::from_str(&request).unwrap_or_else(|e| panic!("request: {e}"));
                seen.push(format!("{} {}", value["method"], value["params"]));
            }
            ClientMessage::ClientShellPaneInput { pane_id, .. } => {
                seen.push(format!("input {pane_id}"));
            }
            _ => {}
        }
    }
    seen
}

/// A Herdr 1 terminal on the private peer (host `A`), its rows painted.
pub(crate) fn herdr1(cx: &mut TestAppContext) -> (Entity<Smoke>, Receipts, &mut VisualTestContext) {
    let (view, receipts, cx) = crate::shell::search::tests::terminal(cx);
    settle(&view, cx);
    h1_received(&view, &receipts, cx);
    (view, receipts, cx)
}

pub(crate) fn wait_for(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    what: &str,
    condition: impl Fn(&Smoke) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !view.update(cx, |this, cx| {
        this.poll_terminal(cx);
        condition(this)
    }) {
        assert!(Instant::now() < deadline, "{what}");
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
    cx.run_until_parked();
}

pub(crate) fn focused(this: &Smoke) -> Option<String> {
    crate::board::snapshot(&this.terminal.live).and_then(|s| s.focused_pane_id.clone())
}

/// A Herdr 2 test's view, the mock's data-channel receipts, the fixture
/// root and the window.
pub(crate) type Herdr2<'a> = (
    Entity<Smoke>,
    std::sync::mpsc::Receiver<(u32, Vec<u8>)>,
    std::path::PathBuf,
    &'a mut VisualTestContext,
);

/// A Herdr 2 session `yebisu` on host `pro-dev` over the recorded mock
/// core, with `t2` reporting an agent status; `t1` is focused. Returns the
/// mock's data-channel receipts (terminal input) and the fixture root.
pub(crate) fn herdr2<'a>(cx: &'a mut TestAppContext, test: &str) -> Herdr2<'a> {
    herdr2_after(cx, test, &[])
}

/// Starts the session `name` on `root` over a recorded connection to `core`.
pub(crate) fn start_session(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    name: &str,
    root: &std::path::Path,
    core: &crate::core_mock::Host,
) -> std::sync::mpsc::Receiver<(u32, Vec<u8>)> {
    let (backend, receipts) = core
        .recorded(false)
        .unwrap_or_else(|error| panic!("mock core: {error}"));
    let start = root.to_path_buf();
    view.update(cx, |this, _| {
        this.select_host("pro-dev");
        let generation = this.terminal.link.reset_for_core();
        this.terminal.core_mode = true;
        this.terminal.live = crate::live::Live::default();
        this.terminal.core = Some(
            Session::start_named(
                SessionTarget {
                    host: "pro-dev".into(),
                    name: name.into(),
                    focus: None,
                    expected_core_id: None,
                    initial_doc_selection: None,
                },
                generation,
                this.terminal.link.inbox.clone(),
                move || Ok(backend),
                Some(start),
                Mailbox::detached(),
                Default::default(),
            )
            .unwrap_or_else(|error| panic!("start {name}: {error}")),
        );
    });
    wait_for(view, cx, "Herdr 2 connected", |this| {
        this.terminal.live.connected
    });
    receipts
}

/// `herdr2`, after the sessions `earlier` were opened (and saved) first.
pub(crate) fn herdr2_after<'a>(
    cx: &'a mut TestAppContext,
    test: &str,
    earlier: &[&str],
) -> Herdr2<'a> {
    herdr2_on(cx, test, earlier, &Default::default())
}

/// `herdr2_after` over the test's own `core`.
pub(crate) fn herdr2_on<'a>(
    cx: &'a mut TestAppContext,
    test: &str,
    earlier: &[&str],
    core: &crate::core_mock::Host,
) -> Herdr2<'a> {
    let root =
        std::env::temp_dir().join(format!("yebisu-agent-menu-{test}-{}", std::process::id()));
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1376.), px(1032.)));
    for name in earlier {
        start_session(&view, cx, name, &root, &Default::default());
    }
    let receipts = start_session(&view, cx, "yebisu", &root, core);
    view.update(cx, |this, cx| {
        let status = serde_json::from_value(json!({
            "app": "claude", "state": "working", "title": "agent t2",
        }))
        .unwrap_or_else(|e| panic!("status: {e}"));
        let core = this
            .terminal
            .core
            .as_ref()
            .unwrap_or_else(|| panic!("core"));
        core.statuses_mailbox().publish(vec![CoreStatus {
            address: "t2".into(),
            status: Some(status),
        }]);
        cx.notify();
    });
    settle(&view, cx);
    // Start from t1, so an Open of t2 is a change the worker makes.
    view.update(cx, |this, _| {
        this.try_core_command(crate::core::Command::FocusAddress("t1".into()))
            .unwrap_or_else(|error| panic!("focus t1: {error}"));
    });
    wait_for(&view, cx, "t1 focused", |this| {
        focused(this).as_deref() == Some("t1")
    });
    assert!(
        cx.debug_bounds(H2_ROW).is_some(),
        "the Herdr 2 agent row is drawn"
    );
    while receipts.try_recv().is_ok() {}
    (view, receipts, root, cx)
}

/// Ends a Herdr 2 test: the session stops and its fixtures go.
pub(crate) fn end_herdr2(view: &Entity<Smoke>, cx: &mut VisualTestContext, root: &std::path::Path) {
    view.update(cx, |this, _| {
        this.terminal.core.take();
    });
    let _ = std::fs::remove_dir_all(root);
}

/// H1 (G1): each input on a Herdr 1 row opens that row's menu with Open,
/// Pin Agent, Rename…, Mute Alerts, Send Esc in order, without moving focus, pinning, renaming or
/// sending anything to the peer.
#[gpui::test]
fn herdr1_row_opens_its_menu_by_every_input(cx: &mut TestAppContext) {
    let (view, receipts, cx) = herdr1(cx);
    for input in INPUTS {
        assert!(menu(&view, cx).is_null(), "{input:?}: no menu before");
        send(cx, H1_ROW, input);
        assert_eq!(
            menu(&view, cx),
            json!({"kind": "herdr1", "host": "A", "pane": "w1:p1",
                   "items": ["open", "pin", "rename", "mute", "send-esc"]}),
            "{input:?}"
        );
        assert_eq!(drawn(cx), [OPEN, PIN, RENAME, ESC], "{input:?}");
        view.read_with(cx, |this, _| {
            assert!(this.terminal.navigating.is_none(), "{input:?}: no move");
            assert!(this.shell.rename.session.is_none(), "{input:?}: no rename");
            assert!(this.shell.sidebar.long_press.is_none());
        });
        assert_eq!(
            h1_received(&view, &receipts, cx),
            Vec::<String>::new(),
            "{input:?}: the peer got nothing"
        );
        close_menu(&view, cx);
    }
    view.read_with(cx, |this, _| {
        let id = crate::shell::sidebar::AgentIdentity {
            host: "A".into(),
            kind: crate::shell::HerdrKind::Herdr1,
            pane: "w1:p1".into(),
        };
        assert!(!this.shell.sidebar.is_agent_pinned(&id, "boot-v1"));
    });
}

/// H2 (G2): each input on a Herdr 2 row opens its menu without Rename…; Open
/// focuses `t2` through the Herdr 2 route.
#[gpui::test]
fn herdr2_row_opens_its_menu_by_every_input(cx: &mut TestAppContext) {
    let (view, receipts, root, cx) = herdr2(cx, "inputs");
    for input in INPUTS {
        send(cx, H2_ROW, input);
        assert_eq!(
            menu(&view, cx),
            json!({"kind": "herdr2", "host": "pro-dev", "pane": "yebisu\u{0}t2",
                   "items": ["open", "pin", "mute", "send-esc"]}),
            "{input:?}"
        );
        assert_eq!(drawn(cx), [OPEN, PIN, ESC], "{input:?}");
        assert!(
            view.read_with(cx, |this, _| focused(this)).as_deref() == Some("t1"),
            "{input:?}: opening the menu moves nothing"
        );
        close_menu(&view, cx);
    }
    send(cx, H2_ROW, Input::Secondary);
    let open = middle(cx, OPEN);
    click(cx, open, MouseButton::Left, Modifiers::none());
    assert!(menu(&view, cx).is_null(), "Open closes the menu");
    wait_for(&view, cx, "Open focuses t2", |this| {
        focused(this).as_deref() == Some("t2")
    });
    view.read_with(cx, |this, _| {
        assert_eq!(this.terminal.reconnect.target, "pro-dev");
        assert!(this.shell.rename.session.is_none());
    });
    assert!(
        receipts.try_recv().is_err(),
        "no menu input reached a terminal"
    );
    end_herdr2(&view, cx, &root);
}

/// H5 (G5): a plain click moves to the agent once and opens no menu; a
/// middle click, a Control+Shift click and a long press that did not start
/// open none either.
#[gpui::test]
fn only_the_menu_inputs_open_it(cx: &mut TestAppContext) {
    let (view, receipts, cx) = herdr1(cx);
    let at = middle(cx, H1_ROW);
    click(cx, at, MouseButton::Middle, Modifiers::none());
    let shift = Modifiers {
        shift: true,
        ..control()
    };
    click(cx, at, MouseButton::Left, shift);
    assert!(
        menu(&view, cx).is_null(),
        "Control+Shift is no secondary click"
    );
    for phase in [TouchPhase::Moved, TouchPhase::Ended, TouchPhase::Cancelled] {
        long_press(cx, at, phase);
        assert!(menu(&view, cx).is_null(), "{phase:?}");
    }
    // A press outside every row (the sidebar header, the terminal) opens no
    // menu of any kind: each row's layer answers only inside its row.
    for outside in [gpui::point(at.x, px(2.)), gpui::point(px(900.), px(500.))] {
        long_press(cx, outside, TouchPhase::Started);
        view.read_with(cx, |this, _| {
            assert!(this.qa_agent_menu_field().is_null(), "{outside:?}");
            assert!(this.shell.sidebar.long_press.is_none(), "{outside:?}");
            assert!(this.shell.rename.tab_menu.is_none(), "{outside:?}");
        });
    }
    let requests = h1_received(&view, &receipts, cx);
    // The Control+Shift click is a plain tap: one focus of the agent's pane.
    assert_eq!(
        requests.iter().filter(|r| r.contains("w1:p1")).count(),
        1,
        "{requests:?}"
    );
    view.update(cx, |this, _| this.terminal.navigating = None);
    click(cx, at, MouseButton::Left, Modifiers::none());
    assert!(menu(&view, cx).is_null(), "a plain click opens no menu");
    let requests = h1_received(&view, &receipts, cx);
    assert_eq!(
        requests.iter().filter(|r| r.contains("w1:p1")).count(),
        1,
        "{requests:?}"
    );
}

/// A menu near the window's edge opens above its row, and goes when the list
/// scrolls the row away.
#[gpui::test]
fn issue_814_a_menu_leaves_its_row_in_view(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = herdr1(cx);
    let height = |cx: &mut VisualTestContext, selector| {
        cx.debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector}"))
    };
    for input in [Input::LongPress, Input::Secondary, Input::ControlClick] {
        // Room for the menu below the row.
        cx.simulate_resize(size(px(1200.), px(1000.)));
        cx.run_until_parked();
        send(cx, H1_ROW, input);
        let (row, menu) = (height(cx, H1_ROW), height(cx, "sidebar-agent-menu"));
        assert_eq!(menu.top(), row.bottom(), "below the row");
        close_menu(&view, cx);
        // None: the window ends a little below the row.
        let window = row.bottom() + px(120.);
        assert!(menu.size.height > px(120.) && row.top() > menu.size.height);
        cx.simulate_resize(size(px(1200.), window));
        cx.run_until_parked();
        send(cx, H1_ROW, input);
        let (row, menu) = (height(cx, H1_ROW), height(cx, "sidebar-agent-menu"));
        assert!(!menu.intersects(&row), "{menu:?} covers {row:?}");
        assert!(menu.top() >= px(0.) && menu.bottom() <= window);
        let position = gpui::point(row.left() + px(8.), row.center().y);
        cx.simulate_event(gpui::ScrollEvent {
            position,
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-200.))),
            ..Default::default()
        });
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("sidebar-agent-menu").is_none(),
            "scrolled away"
        );
    }
}

/// The software keyboard covers the lower part of the window; no item of a
/// menu may be under it.
#[gpui::test]
fn a_menu_opens_above_the_software_keyboard(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = herdr1(cx);
    let height = px(1000.);
    cx.simulate_resize(size(px(1200.), height));
    cx.run_until_parked();
    let top = px(600.);
    view.update(cx, |this, cx| {
        this.shell.fit.insets = Some(gpui::WindowInsets {
            ime: gpui::Edges {
                bottom: height - top,
                ..Default::default()
            },
            ..Default::default()
        });
        cx.notify();
    });
    cx.run_until_parked();
    for input in INPUTS {
        send(cx, H1_ROW, input);
        let row = cx.debug_bounds(H1_ROW).unwrap_or_else(|| panic!("row"));
        let menu = cx.debug_bounds("sidebar-agent-menu");
        let menu = menu.unwrap_or_else(|| panic!("menu"));
        assert!(row.bottom() + menu.size.height > top, "no room below");
        assert!(menu.bottom() <= top, "{input:?}: {menu:?} under {top:?}");
        assert!(menu.top() >= px(0.) && !menu.intersects(&row), "{input:?}");
        close_menu(&view, cx);
    }
}
