use super::{Actions, availability::UnavailableReason, catalog, catalog_effective, core_action};
use crate::{
    core::{SessionInfo, TabInfo},
    mock_peer,
    terminal_view::TerminalView,
};
use gpui::TestAppContext;
use rig::{Peer, Received, Rig};
use sheprd_commands::Command;
use std::time::{Duration, Instant};

#[path = "availability_tests/covers.rs"]
mod covers;
#[path = "availability_tests/herdr2_rows.rs"]
mod herdr2_rows;
#[path = "availability_tests/rig.rs"]
pub(crate) mod rig;

fn session() -> SessionInfo {
    SessionInfo {
        name: "test".into(),
        tabs: vec![TabInfo {
            id: "tab-1".into(),
            label: "one".into(),
            panes: vec!["pane-1".into()],
            active: true,
            focused_pane: 0,
            vertical: false,
            auto_name: false,
            tree: None,
            zoomed: false,
            protected: false,
        }],
        confirmed: true,
        core_id: None,
        statuses: Vec::new(),
        created: 0,
        doc: None,
    }
}

#[test]
fn current_session_drives_specific_reasons_and_commands() {
    let mut current = session();
    assert!(core_action(Command::SplitRight, &current).is_ok());
    assert!(matches!(
        core_action(Command::NextTab, &current),
        Err(UnavailableReason::NeedTwoTabs)
    ));
    assert!(matches!(
        core_action(Command::TabNumber(3), &current),
        Err(UnavailableReason::MissingTab {
            number: 3,
            count: 1
        })
    ));
    assert!(matches!(
        core_action(Command::NextPane, &current),
        Err(UnavailableReason::NeedTwoPanes)
    ));
    current.tabs[0].panes.push("pane-2".into());
    assert!(core_action(Command::SplitRight, &current).is_ok());
    assert!(matches!(
        core_action(Command::FocusUp, &current),
        Err(UnavailableReason::WrongOrientation)
    ));
    assert!(matches!(
        core_action(Command::FocusLeft, &current),
        Err(UnavailableReason::WrongOrientation)
    ));
    assert!(core_action(Command::FocusRight, &current).is_ok());
    current.tabs[0].protected = true;
    assert!(matches!(
        core_action(Command::SplitRight, &current),
        Err(UnavailableReason::ProtectedLayout)
    ));
}

#[test]
fn offline_local_commands_and_masked_rows_keep_consistent_reasons() {
    let terminal = TerminalView {
        open: true,
        ..TerminalView::default()
    };
    let rows = catalog(&terminal);
    for row in &rows {
        assert_eq!(row.available, row.reason.is_none(), "{}", row.label);
        if matches!(row.info.command, Command::Palette | Command::ToggleSidebar) {
            assert!(row.available, "{} remains local offline", row.label);
        }
    }
    let mut masked = TerminalView {
        open: true,
        ..TerminalView::default()
    };
    masked.input.options.command_control = true;
    let state = Actions {
        terminal_priority: true,
        ..Actions::default()
    };
    for row in catalog_effective(&masked, &state, true) {
        assert!(!row.available, "{}", row.label);
        assert!(row.reason.is_some(), "{}", row.label);
    }
}

#[test]
fn missing_legacy_tab_is_derived_from_the_focused_workspace() {
    use sheprd_client::protocol::ClientShellSnapshot;
    use std::sync::Arc;
    let Ok(snapshot) = serde_json::from_str::<ClientShellSnapshot>(mock_peer::SNAPSHOT) else {
        panic!("snapshot fixture is invalid");
    };
    let Some(workspace) = snapshot.focused_workspace_id.as_ref() else {
        panic!("fixture has no focused workspace");
    };
    let count = snapshot
        .tabs
        .iter()
        .filter(|tab| &tab.workspace_id == workspace)
        .count();
    assert!(count < 9, "fixture must contain a missing tab");
    let mut terminal = TerminalView {
        open: true,
        ..TerminalView::default()
    };
    terminal.live.connected = true;
    terminal
        .live
        .apply(sheprd_client::ClientEvent::Snapshot(Arc::new(snapshot)));
    let rows = catalog(&terminal);
    let Some(row) = rows
        .iter()
        .find(|row| row.info.command == Command::TabNumber(9))
    else {
        panic!("Tab 9 is missing from the catalog");
    };
    assert_eq!(
        row.unavailable_reason,
        Some(UnavailableReason::MissingTab { number: 9, count })
    );
}

#[test]
fn legacy_availability_follows_request_target_and_host_state() {
    use super::availability::evaluate;
    use crate::board::{Navigation, Target, snapshot};
    use sheprd_client::{ClientEvent, VersionMismatch, protocol::ClientShellSnapshot};
    use std::sync::Arc;

    let Ok(fixture) = serde_json::from_str::<ClientShellSnapshot>(mock_peer::SNAPSHOT) else {
        panic!("invalid recorded snapshot")
    };
    let mut terminal = TerminalView {
        open: true,
        ..TerminalView::default()
    };
    terminal.live.connected = true;
    terminal
        .live
        .apply(ClientEvent::Snapshot(Arc::new(fixture)));
    let Some(shown) = snapshot(&terminal.live) else {
        panic!("snapshot missing")
    };
    let Some(workspace) = shown.focused_workspace_id.as_ref() else {
        panic!("focused workspace missing")
    };
    assert_eq!(
        shown
            .tabs
            .iter()
            .filter(|tab| &tab.workspace_id == workspace)
            .count(),
        1,
        "fixture must have one tab"
    );
    let Some((method, _)) = sheprd_commands::request(Command::NextTab, shown) else {
        panic!("pinned request builder refused single-tab cycle")
    };
    terminal.live.methods.push(method.as_str().to_owned());
    assert!(
        evaluate(&terminal, Command::NextTab, None).is_ok(),
        "Herdr 1 cycles a single tab when the request is supported"
    );
    terminal.live.methods.clear();
    assert_eq!(
        evaluate(&terminal, Command::NextTab, None),
        Err(UnavailableReason::MissingMethod)
    );
    terminal.live.connected = false;
    assert_eq!(
        evaluate(&terminal, Command::NextTab, None),
        Err(UnavailableReason::Disconnected)
    );
    assert!(evaluate(&terminal, Command::ToggleSidebar, None).is_ok());
    terminal.live.connected = true;
    terminal.reconnect.suspended = true;
    assert_eq!(
        evaluate(&terminal, Command::NextTab, None),
        Err(UnavailableReason::Suspended)
    );
    terminal.reconnect.suspended = false;
    terminal.navigating = Some(Navigation {
        boot: "boot-v1".into(),
        revision: 7,
        target: Target::Command,
        request: "pending".into(),
    });
    assert_eq!(
        evaluate(&terminal, Command::NextTab, None),
        Err(UnavailableReason::Pending)
    );
    terminal.navigating = None;
    let _ = terminal
        .live
        .version_mismatch
        .set(VersionMismatch::DaemonOutdated {
            server_version: None,
        });
    assert_eq!(
        evaluate(&terminal, Command::NextTab, None),
        Err(UnavailableReason::Version)
    );
    assert!(evaluate(&terminal, Command::ToggleSidebar, None).is_ok());
}

/// Toggle Sidebar by its key, from the OS menu and in the palette: each one
/// changes the drawn sidebar once. The menu comes after a close of the palette,
/// which has to give the terminal its focus back.
#[track_caller]
fn toggle_the_sidebar_every_way(rig: &mut Rig, case: &str) {
    for way in ["its key", "the palette", "the menu"] {
        toggle_the_sidebar_by(rig, way, case);
    }
}

#[track_caller]
fn toggle_the_sidebar_by(rig: &mut Rig, way: &str, case: &str) {
    let before = rig.sidebar();
    match way {
        "its key" => rig.press_shortcut("toggle_sidebar"),
        "the menu" => rig.choose_in_menu("toggle_sidebar"),
        _ => {
            rig.open_palette(case);
            rig.find_row("toggle_sidebar");
            rig.press_keys("enter");
            rig.assert_palette(false, case);
        }
    }
    assert_eq!(rig.sidebar(), before.other(), "{case}: by {way}");
}

/// The palette from the painted … menu and by its key, each with a field that
/// takes a query.
#[track_caller]
fn open_the_palette_every_way(rig: &mut Rig, case: &str) {
    for way in ["the … menu", "its key"] {
        open_the_palette_from(rig, way, case);
    }
}

#[track_caller]
fn open_the_palette_from(rig: &mut Rig, way: &str, case: &str) {
    let case = format!("{case}: from {way}");
    if way == "the … menu" {
        rig.click_on("shell-more");
        rig.click_on("shell-overflow-item-Command palette");
    } else {
        rig.press_keys("cmd-shift-p");
    }
    rig.assert_palette(true, &case);
    rig.cx.simulate_input("query");
    rig.cx.run_until_parked();
    rig.cx.update(|window, cx| {
        let state = rig.view.read(cx).palette_qa(window);
        assert_eq!(state["query"], "query", "{case}: {state}");
    });
    rig.close_palette();
}

/// Runs `act` while the host leaves one request unanswered. False when that
/// took longer than such a request lives: the Herdr 2 client gives it up after
/// 10 s, and the Herdr 1 peer answers after 50 s.
fn while_a_request_is_held(
    cx: &mut TestAppContext,
    herdr2: bool,
    case: &str,
    act: fn(&mut Rig, &str),
) -> bool {
    let (mut rig, release) = if herdr2 {
        (Rig::on(cx, true), None)
    } else {
        let (client, received, release) =
            mock_peer::connect_controlled().unwrap_or_else(|e| panic!("peer: {e}"));
        (Rig::herdr1(cx, (client, received)), Some(release))
    };
    let rig = &mut rig;
    let panes = |this: &mut crate::app::Smoke| {
        crate::board::snapshot(&this.terminal.live).map_or(0, |shown| shown.panes.len())
    };
    let before = rig.view.update(rig.cx, |this, _| panes(this));
    rig.received();
    let runs = match &rig.peer {
        Peer::Herdr2(host, _) => Some(host.runs().clone()),
        Peer::Herdr1(_) => None,
    };
    if let Some(runs) = &runs {
        runs.hold();
    }
    let start = Instant::now();
    let expired = || start.elapsed() > Duration::from_secs(if herdr2 { 10 } else { 50 });
    rig.press_shortcut(if herdr2 { "new_tab" } else { "split_right" });
    let mut sent = Vec::new();
    rig.pump("the host took the request", |_| {
        expired() || runs.as_ref().is_none_or(|runs| runs.waiting() == 1)
    });
    while !herdr2 && sent.is_empty() {
        assert!(start.elapsed() < rig::PATIENCE, "{case}: no split request");
        sent.extend(rig.received().requests);
    }

    act(rig, case);

    let rest = rig.received();
    assert_eq!(rest, Received::default(), "{case}: sent while held");
    if let Some(runs) = runs {
        if expired() {
            return false;
        }
        assert_eq!(runs.waiting(), 1, "{case}: the request was answered");
        runs.release();
        rig.pump("the held tab arrives", |this| {
            expired() || this.core_tabs().len() == 2
        });
        return rig.view.update(rig.cx, |this, _| this.core_tabs().len()) == 2;
    }
    assert_eq!(sent, ["pane.split"], "{case}");
    let pending = rig
        .view
        .read_with(rig.cx, |this, _| this.terminal.navigating.is_some());
    if expired() {
        return false;
    }
    assert!(pending, "{case}: the request was answered");
    if let Some(release) = release {
        release.send(()).unwrap_or_else(|e| panic!("release: {e}"));
    }
    rig.pump("the held split arrives", |this| panes(this) == before + 1);
    true
}

/// pal/5.22 and pal/5.23: a request the host has taken and not answered.
#[gpui::test]
fn local_commands_work_while_a_request_is_held(cx: &mut TestAppContext) {
    for herdr2 in [false, true] {
        for (item, act) in [
            (
                "pal/5.22",
                toggle_the_sidebar_every_way as fn(&mut Rig, &str),
            ),
            ("pal/5.23", open_the_palette_every_way),
        ] {
            let case = format!("{item}: a request held, Herdr 2: {herdr2}");
            assert!(
                (0..6).any(|_| while_a_request_is_held(cx, herdr2, &case, act)),
                "{case}: no request was held until the end, or none was answered"
            );
        }
    }
}

/// pal/5.20 and pal/5.21: the app dials a lost host again after a second, so
/// the host is away in three different ways.
#[gpui::test]
fn sidebar_and_palette_work_while_the_host_is_away(cx: &mut TestAppContext) {
    for herdr2 in [false, true] {
        let mut rig = Rig::on(cx, herdr2);
        let rig = &mut rig;
        let check = |rig: &mut Rig, moment: &str| {
            let case = format!("host away, {moment}, Herdr 2: {herdr2}");
            toggle_the_sidebar_every_way(rig, &format!("pal/5.20: {case}"));
            open_the_palette_every_way(rig, &format!("pal/5.21: {case}"));
        };
        rig.received();
        rig.lose_host();
        check(rig, "before the first redial");
        let dial = rig.redial();
        check(rig, "while the redial is on its way");
        assert_eq!(
            rig.fail(dial),
            Received::default(),
            "pal/5.20 pal/5.21: something was sent to the host that is dialed"
        );
        check(rig, "after the redial failed");
        assert_eq!(rig.received(), Received::default(), "pal/5.20 pal/5.21");
    }
}
