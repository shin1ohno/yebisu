use super::{Actions, availability::UnavailableReason, catalog, catalog_effective, core_action};
use crate::{
    core::{SessionInfo, TabInfo},
    terminal_view::TerminalView,
};
use sheprd_commands::Command;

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
    let Ok(snapshot) = serde_json::from_str::<ClientShellSnapshot>(crate::mock_peer::SNAPSHOT)
    else {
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

    let Ok(fixture) = serde_json::from_str::<ClientShellSnapshot>(crate::mock_peer::SNAPSHOT)
    else {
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
