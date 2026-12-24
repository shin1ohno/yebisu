//! Every pane of a Herdr 1 snapshot is a terminal search can find, agent or
//! not. The Herdr 2 side is in `herdr2_frame_tests/kin_rows.rs`.
use super::*;

fn snapshot() -> ClientShellSnapshot {
    serde_json::from_str(crate::mock_peer::SNAPSHOT).unwrap_or_else(|e| panic!("fixture: {e}"))
}

#[test]
fn a_herdr1_shell_is_a_terminal_without_a_status() {
    let mut snapshot = snapshot();
    let mut shell = snapshot.panes[0].clone();
    shell.pane_id = "w1:p9".into();
    shell.label = None;
    shell.cwd = Some("/Users/sh1/src/yebisu/".into());
    shell.foreground_cwd = None;
    snapshot.panes.push(shell);
    snapshot.tabs[0].custom_label = false;
    let terminals = herdr1(&snapshot);
    assert_eq!(terminals.len(), snapshot.panes.len());
    let shell = terminals
        .iter()
        .find(|terminal| terminal.pane == "w1:p9")
        .unwrap_or_else(|| panic!("the shell"));
    assert_eq!(shell.status, SidebarStatus::NoStatus);
    assert_eq!(shell.label(), "yebisu", "called by its folder");
    assert_eq!(shell.parent, None);
    assert!(shell.words().contains("/Users/sh1/src/yebisu"));
    assert!(shell.words().contains("w1:p9"));

    snapshot.tabs[0].custom_label = true;
    snapshot.tabs[0].label = "deploy\u{7}".into();
    let named = herdr1(&snapshot);
    assert!(
        named
            .iter()
            .filter(|terminal| terminal.name.is_empty())
            .all(|terminal| terminal.label() == "deploy"),
        "a shell in a named tab is called by the tab"
    );
}
