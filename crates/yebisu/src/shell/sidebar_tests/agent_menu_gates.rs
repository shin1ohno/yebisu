//! SH1-347 gates: a Herdr 2 Open from the menu still passes every check of
//! the row's route (stale row, missing agent, unconfirmed or changed
//! session, a sheet, a suspended app), and Herdr 1's Open, Pin and Rename…
//! keep their actions.
use super::agent_menu::{
    ESC, H1_ROW, H2_ROW, Input, OPEN, PIN, RENAME, click, close_menu, drawn, end_herdr2, focused,
    h1_received, herdr1, herdr2, herdr2_after, menu, middle, send, wait_for,
};
use crate::{
    app::Smoke,
    shell::{
        HerdrKind,
        sidebar::{AgentIdentity, view::SidebarTap},
    },
};
use gpui::{Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext};
use serde_json::json;

/// Opens the Herdr 2 row's menu, changes what it was drawn for with
/// `stale`, and picks Open. Returns the status line after the pick.
fn pick_stale(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    stale: impl FnOnce(&mut SidebarTap),
) -> String {
    send(cx, H2_ROW, Input::Secondary);
    view.update(cx, |this, _| {
        let menu = this
            .shell
            .sidebar
            .agent_menu
            .as_mut()
            .unwrap_or_else(|| panic!("menu"));
        stale(&mut menu.tap);
    });
    let open = middle(cx, OPEN);
    click(cx, open, MouseButton::Left, Modifiers::none());
    assert!(menu(view, cx).is_null(), "a refused Open closes the menu");
    view.read_with(cx, |this, _| this.terminal.live.status.clone())
}

fn set_pane(tap: &mut SidebarTap, to: &str) {
    if let SidebarTap::Agent { pane, .. } = tap {
        *pane = to.into();
    }
}

/// Lets the worker act on whatever was queued, then reads the focus.
fn settled_focus(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Option<String> {
    for _ in 0..20 {
        view.update(cx, |this, cx| this.poll_terminal(cx));
        cx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    view.read_with(cx, |this, _| focused(this))
}

/// H3 (G3): a menu drawn under an older generation or boot is refused;
/// an address the session no longer has moves nothing.
#[gpui::test]
fn a_stale_herdr2_menu_moves_nothing(cx: &mut TestAppContext) {
    let (view, receipts, root, cx) = herdr2(cx, "stale");
    let tabs = view.read_with(cx, |this, _| this.core_tabs().len());
    let status = pick_stale(&view, cx, |tap| {
        if let SidebarTap::Agent { generation, .. } = tap {
            *generation = generation.wrapping_sub(1);
        }
    });
    assert!(status.contains("Stale Herdr 2 row"), "{status}");
    let status = pick_stale(&view, cx, |tap| {
        if let SidebarTap::Agent { boot, .. } = tap {
            boot.push_str("-old");
        }
    });
    assert!(status.contains("Stale Herdr 2 row"), "{status}");
    view.update(cx, |this, _| this.terminal.live.status.clear());
    pick_stale(&view, cx, |tap| set_pane(tap, "yebisu\0t9"));
    assert_eq!(settled_focus(&view, cx).as_deref(), Some("t1"));
    view.read_with(cx, |this, _| {
        assert_eq!(this.core_tabs().len(), tabs, "no terminal was added");
    });
    assert!(receipts.try_recv().is_err(), "no terminal got input");
    end_herdr2(&view, cx, &root);
}

/// H3 (G3): another session's agent is opened only while that session is
/// listed, confirmed, holds the agent and is the same core.
#[gpui::test]
fn another_sessions_agent_is_checked_before_it_opens(cx: &mut TestAppContext) {
    let (view, _receipts, root, cx) = herdr2_after(cx, "sessions", &["ghost"]);
    let listed = br#"["other",["another-core",[{"address":"t3","state":"live","name":"agent 3","status":{"state":"working","title":"Third"}}]]]
["ghost",null]
"#;
    view.update(cx, |this, _| {
        let core = this
            .terminal
            .core
            .as_ref()
            .unwrap_or_else(|| panic!("core"));
        core.publish_discovery(Some(&root), "pro-dev", listed)
            .unwrap_or_else(|error| panic!("catalog: {error}"));
    });
    for (pane, refusal) in [
        ("nowhere\0t1", "Stale Herdr 2 session"),
        ("ghost\0t1", "Herdr 2 session is unconfirmed"),
        ("other\0t9", "Stale Herdr 2 agent"),
    ] {
        let status = pick_stale(&view, cx, |tap| set_pane(tap, pane));
        assert!(status.contains(refusal), "{pane:?}: {status}");
        assert_eq!(settled_focus(&view, cx).as_deref(), Some("t1"), "{pane:?}");
    }
    // The listed core is `another-core`; this one says `c0ffee`.
    view.update(cx, |this, _| {
        let (peer, _) =
            crate::core_mock::recorded(false).unwrap_or_else(|error| panic!("peer: {error}"));
        this.terminal.core_test_backend = Some(peer);
    });
    pick_stale(&view, cx, |tap| set_pane(tap, "other\0t3"));
    wait_for(&view, cx, "a changed core is refused", |this| {
        this.terminal
            .live
            .status
            .contains("Herdr 2 session changed")
    });
    view.read_with(cx, |this, _| {
        assert_ne!(focused(this).as_deref(), Some("t3"));
    });
    end_herdr2(&view, cx, &root);
}

/// H6 (G6): with a sheet open, New space open or the app suspended, Open
/// is refused at the pick, even though the menu opened before.
#[gpui::test]
fn open_is_refused_while_a_sheet_or_suspension_holds(cx: &mut TestAppContext) {
    let (view, receipts, root, cx) = herdr2(cx, "modal");
    // A sheet opened after the menu: the pick is refused.
    send(cx, H2_ROW, Input::LongPress);
    assert!(!menu(&view, cx).is_null(), "the menu opened");
    let open = middle(cx, OPEN);
    view.update(cx, |this, _| this.settings_modal = true);
    click(cx, open, MouseButton::Left, Modifiers::none());
    let status = view.update(cx, |this, _| {
        this.settings_modal = false;
        this.terminal.live.status.clone()
    });
    assert!(
        status.contains("Close the sheet first"),
        "settings: {status}"
    );
    assert_eq!(settled_focus(&view, cx).as_deref(), Some("t1"));
    close_menu(&view, cx);
    // Suspended: another session's agent dials nothing.
    let listed = br#"["other",["c0ffee",[{"address":"t3","state":"live","name":"agent 3","status":{"state":"working","title":"Third"}}]]]
"#;
    view.update(cx, |this, _| {
        let core = this
            .terminal
            .core
            .as_ref()
            .unwrap_or_else(|| panic!("core"));
        core.publish_discovery(Some(&root), "pro-dev", listed)
            .unwrap_or_else(|error| panic!("catalog: {error}"));
        this.terminal.reconnect.suspended = true;
    });
    let status = pick_stale(&view, cx, |tap| set_pane(tap, "other\0t3"));
    assert!(status.contains("Resume the app"), "{status}");
    view.update(cx, |this, _| this.terminal.reconnect.suspended = false);
    assert_eq!(settled_focus(&view, cx).as_deref(), Some("t1"));
    // New space opened after the menu (its sheet covers the menu, so the
    // menu's Open handler is run directly): refused too.
    send(cx, H2_ROW, Input::Secondary);
    let refused = view.update(cx, |this, cx| {
        let tap = this
            .shell
            .sidebar
            .agent_menu
            .as_ref()
            .map(|menu| menu.tap.clone())
            .unwrap_or_else(|| panic!("menu"));
        this.open_new_space(cx);
        assert!(this.new_space_open());
        this.open_core_agent(&tap, cx).err().map(|e| e.to_string())
    });
    assert!(
        refused
            .as_deref()
            .is_some_and(|e| e.contains("Close the sheet first")),
        "new space: {refused:?}"
    );
    assert_eq!(settled_focus(&view, cx).as_deref(), Some("t1"));
    assert!(receipts.try_recv().is_err(), "no terminal got input");
    end_herdr2(&view, cx, &root);
}

/// H4 (G4): Herdr 1's Open focuses the row's pane as a tap does; Pin Agent
/// pins it and the menu then says Unpin Agent; Rename… starts the pane's
/// rename.
#[gpui::test]
fn herdr1_items_keep_their_actions(cx: &mut TestAppContext) {
    let (view, receipts, cx) = herdr1(cx);
    let at = middle(cx, H1_ROW);
    click(cx, at, MouseButton::Left, Modifiers::none());
    let tapped = h1_received(&view, &receipts, cx);
    view.update(cx, |this, _| this.terminal.navigating = None);
    send(cx, H1_ROW, Input::Secondary);
    let open = middle(cx, OPEN);
    click(cx, open, MouseButton::Left, Modifiers::none());
    assert!(menu(&view, cx).is_null());
    let opened = h1_received(&view, &receipts, cx);
    assert!(!opened.is_empty(), "Open sends the focus");
    assert_eq!(opened, tapped, "Open does what a tap does");
    view.update(cx, |this, _| this.terminal.navigating = None);

    let id = AgentIdentity {
        host: "A".into(),
        kind: HerdrKind::Herdr1,
        pane: "w1:p1".into(),
    };
    send(cx, H1_ROW, Input::LongPress);
    let pin = middle(cx, PIN);
    click(cx, pin, MouseButton::Left, Modifiers::none());
    assert!(view.read_with(cx, |this, _| {
        this.shell.sidebar.is_agent_pinned(&id, "boot-v1")
    }));
    send(cx, H1_ROW, Input::ControlClick);
    assert_eq!(
        menu(&view, cx)["items"],
        json!(["open", "unpin", "rename", "mute", "send-esc"])
    );
    assert_eq!(drawn(cx), [OPEN, PIN, RENAME, ESC]);
    let unpin = middle(cx, PIN);
    click(cx, unpin, MouseButton::Left, Modifiers::none());
    assert!(!view.read_with(cx, |this, _| {
        this.shell.sidebar.is_agent_pinned(&id, "boot-v1")
    }));

    send(cx, H1_ROW, Input::Secondary);
    let rename = middle(cx, RENAME);
    click(cx, rename, MouseButton::Left, Modifiers::none());
    view.read_with(cx, |this, _| {
        let session = this.shell.rename.session.as_ref();
        assert!(
            session.is_some_and(
                |s| s.target.object == crate::shell::rename::RenameObject::Pane("w1:p1".into())
            ),
            "Rename… starts the pane's rename: {:?}",
            this.terminal.live.status
        );
    });
}

/// H7 (G7): `qa.state`'s `agent_menu` is null without a menu.
#[gpui::test]
fn the_qa_field_is_null_without_a_menu(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = herdr1(cx);
    assert!(menu(&view, cx).is_null());
}

/// H7 (G7): the core peer's agent-menu record is written only by a
/// Simulator build launched with `YEBISU_AGENT_MENU_QA`, and each line names
/// the method, its terminal and, for an attach, whether it was known.
#[test]
fn the_core_record_is_opt_in_and_names_the_terminal() {
    use crate::core_mock::agent_menu::{ENV, enabled, line, record_to};
    let set = |name: &str| name == ENV;
    let unset = |_: &str| false;
    assert!(enabled(true, set));
    assert!(!enabled(true, unset));
    assert!(!enabled(false, set), "never outside the Simulator");
    assert!(!enabled(false, unset));
    let dir = std::env::temp_dir().join(format!("yebisu-agent-menu-record-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("dir: {e}"));
    let path = dir.join("agent-menu-core.jsonl");
    let _ = std::fs::remove_file(&path);
    record_to(
        &path,
        &line("terminal.attach", &json!({"terminal": "t2"}), Some(true)),
    )
    .unwrap_or_else(|e| panic!("write: {e}"));
    record_to(&path, &line("terminal.list", &json!({}), None))
        .unwrap_or_else(|e| panic!("write: {e}"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read: {e}"));
    let lines = text
        .lines()
        .map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap_or_else(|e| panic!("{e}")))
        .collect::<Vec<_>>();
    assert_eq!(
        lines,
        [
            json!({"method": "terminal.attach", "terminal": "t2", "known": true}),
            json!({"method": "terminal.list", "terminal": null, "known": null}),
        ]
    );
    let _ = std::fs::remove_dir_all(&dir);
}
