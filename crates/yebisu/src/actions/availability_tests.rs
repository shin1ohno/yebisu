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
            blocks: Default::default(),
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
        Err(UnavailableReason::Unsupported)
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

/// A connected Herdr 1 terminal whose host has no space open.
fn without_spaces() -> TerminalView {
    use sheprd_client::{ClientEvent, protocol::ClientShellSnapshot};
    let mut fixture = serde_json::from_str::<ClientShellSnapshot>(crate::mock_peer::SNAPSHOT)
        .unwrap_or_else(|error| panic!("snapshot: {error}"));
    fixture.workspaces.clear();
    fixture.tabs.clear();
    fixture.panes.clear();
    fixture.agents.clear();
    fixture.focused_workspace_id = None;
    fixture.focused_tab_id = None;
    fixture.focused_pane_id = None;
    let mut terminal = TerminalView {
        open: true,
        ..TerminalView::default()
    };
    terminal.live.connected = true;
    terminal
        .live
        .apply(ClientEvent::Snapshot(std::sync::Arc::new(fixture)));
    terminal.live.methods = vec!["workspace.create".into(), "tab.create".into()];
    terminal
}

/// With no space open, New tab starts one instead of being refused.
#[test]
fn issue_1899_new_tab_with_no_space_open_starts_a_space_on_herdr1() {
    use super::availability::{evaluate, request};
    use crate::board::snapshot;
    use sheprd_client::Method;
    let mut terminal = without_spaces();
    assert_eq!(evaluate(&terminal, Command::Tab, None), Ok(()));
    let shown = snapshot(&terminal.live).unwrap_or_else(|| panic!("snapshot"));
    assert_eq!(
        request(Command::Tab, shown),
        Some((Method::WorkspaceCreate, serde_json::json!({"focus": true})))
    );
    // A command that needs something open is still refused.
    assert_eq!(
        evaluate(&terminal, Command::SplitRight, None),
        Err(UnavailableReason::MissingTarget)
    );
    // The host must offer what New tab now sends.
    terminal.live.methods = vec!["tab.create".into()];
    assert_eq!(
        evaluate(&terminal, Command::Tab, None),
        Err(UnavailableReason::MissingMethod)
    );
}

/// The same on Herdr 2: a readable document without spaces gets a shared
/// space; every other session keeps its plain new tab.
#[test]
fn issue_1899_new_tab_with_no_space_open_starts_a_shared_space_on_herdr2() {
    use crate::core::{Command as CoreCommand, DocCatalog, DocRows, DocSpace};
    let doc = |state| {
        Some(DocCatalog {
            made: None,
            state,
            selected: None,
            local: Vec::new(),

            unplaced: None,
            version: 1,
        })
    };
    let mut current = session();
    let tab = current.tabs.clone();
    current.tabs.clear();
    current.doc = doc(DocRows::Readable(Vec::new()));
    assert!(matches!(
        core_action(Command::Tab, &current),
        Ok(CoreCommand::NewDocSpace(0))
    ));
    current.doc = doc(DocRows::Unreadable);
    assert!(matches!(
        core_action(Command::Tab, &current),
        Ok(CoreCommand::NewTab)
    ));
    current.doc = None;
    assert!(matches!(
        core_action(Command::Tab, &current),
        Ok(CoreCommand::NewTab)
    ));
    // An iPad-only tab is open: the new one joins it.
    current.tabs = tab;
    current.doc = doc(DocRows::Readable(Vec::new()));
    assert!(matches!(
        core_action(Command::Tab, &current),
        Ok(CoreCommand::NewTab)
    ));
    // A space is there, though none of its tabs is drawn.
    current.tabs.clear();
    current.doc = doc(DocRows::Readable(vec![DocSpace {
        id: "sp1".into(),
        name: "Build".into(),
        auto_name: false,
        unconfirmed: false,
        folder: String::new(),
        tabs: Vec::new(),
        busy: Vec::new(),
    }]));
    assert!(matches!(
        core_action(Command::Tab, &current),
        Ok(CoreCommand::NewTab)
    ));
}

/// Move Tab Left and Right on both Herdrs: one place, round the end.
#[test]
fn issue_1003_the_tab_in_use_moves_one_place() {
    use super::availability::evaluate;
    use crate::core::Command as CoreCommand;
    use sheprd_client::protocol::ClientShellSnapshot;
    let (left, right) = (Command::MoveTabPrevious, Command::MoveTabNext);
    for command in [left, right] {
        assert!(super::supported(command) && super::core_recognizes(command));
        assert_eq!(
            core_action(command, &session()).err(),
            Some(UnavailableReason::NeedTwoTabs)
        );
    }
    let mut current = session();
    current.tabs = ["a", "b", "c"]
        .map(|id| TabInfo {
            id: id.into(),
            active: id == "b",
            ..current.tabs[0].clone()
        })
        .into();
    for (command, expected) in [(left, false), (right, true)] {
        match core_action(command, &current) {
            Ok(CoreCommand::MoveTab(id, forward)) => {
                assert_eq!((id.as_str(), forward), ("b", expected));
            }
            _ => panic!("{command:?}"),
        }
    }

    let mut fixture = serde_json::from_str::<ClientShellSnapshot>(crate::mock_peer::SNAPSHOT)
        .unwrap_or_else(|error| panic!("snapshot: {error}"));
    let mut terminal = without_spaces();
    terminal.live.methods = vec!["tab.move".into()];
    terminal.live.snapshot = Some(std::sync::Arc::new(fixture.clone()));
    assert_eq!(
        evaluate(&terminal, left, None),
        Err(UnavailableReason::NeedTwoTabs)
    );
    let mut second = fixture.tabs[0].clone();
    second.tab_id = "w1:t2".into();
    fixture.tabs.push(second);
    let request = super::availability::request(left, &fixture);
    let (method, params) = request.unwrap_or_else(|| panic!("no request"));
    assert_eq!(method.as_str(), "tab.move");
    assert_eq!(
        params,
        serde_json::json!({"tab_id": "w1:t1", "insert_index": 2})
    );
    terminal.live.snapshot = Some(std::sync::Arc::new(fixture));
    assert_eq!(evaluate(&terminal, left, None), Ok(()));
}

/// New Worktree is offered where one can be made, and says where it goes.
#[test]
fn issue_855_a_new_worktree_uses_the_hosts_directory() {
    use super::availability::evaluate;
    use sheprd_client::protocol::ClientShellSnapshot;
    let mut fixture = serde_json::from_str::<ClientShellSnapshot>(crate::mock_peer::SNAPSHOT)
        .unwrap_or_else(|error| panic!("snapshot: {error}"));
    fixture.worktree_directory = "/srv/trees".into();
    if let Some(tree) = &mut fixture.workspaces[0].worktree {
        tree.label = "yebisu".into();
    }
    let mut terminal = without_spaces();
    let worktree = Command::NewWorktree;
    assert!(super::supported(worktree));
    assert_eq!(
        evaluate(&terminal, worktree, None),
        Err(UnavailableReason::MissingTarget)
    );
    terminal.live.snapshot = Some(std::sync::Arc::new(fixture));
    assert_eq!(
        evaluate(&terminal, worktree, None),
        Err(UnavailableReason::MissingMethod)
    );
    terminal.live.methods = vec!["worktree.create".into()];
    assert_eq!(evaluate(&terminal, worktree, None), Ok(()));
    let origin = crate::shell::worktree::origin(&terminal, None);
    let origin = origin.unwrap_or_else(|why| panic!("{why}"));
    let place = origin.place("fix/ime");
    assert_eq!(place.as_deref(), Some("/srv/trees/yebisu/fix-ime"));
    assert_eq!(origin.place(""), None);
}
