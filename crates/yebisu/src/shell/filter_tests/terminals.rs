//! The filter finds an agent by everything its terminal is known by, not
//! only by the name its row shows.
use super::*;
use crate::shell::sidebar::{model::HostLink, terminals::HostTerminal};

fn line(pane: &str) -> AgentLine {
    AgentLine {
        shown: "Claude Code".into(),
        space: Some("billing".into()),
        space_id: None,
        tab_name: None,
        notes: Default::default(),
        row: agent("pro-dev", "Claude Code", pane),
    }
}

fn terminal(pane: &str) -> HostTerminal {
    HostTerminal {
        pane: pane.into(),
        parent: None,
        status: SidebarStatus::Idle,
        name: String::new(),
        title: String::new(),
        program: "claude".into(),
        folder: "/src/yebisu".into(),
        space: Some("office".into()),
        tab: 1,
        tab_name: String::new(),
    }
}

fn host() -> HostEntry {
    let mut host = HostEntry::new("pro-dev", HerdrKind::Herdr1, HostLink::Connected);
    host.terminals = vec![
        HostTerminal {
            title: "finalize #1234".into(),
            ..terminal("p1")
        },
        HostTerminal {
            name: "wt-pr-3754-finalize".into(),
            ..terminal("p2")
        },
        HostTerminal {
            name: "api".into(),
            ..terminal("p3")
        },
        HostTerminal {
            tab_name: "deploy".into(),
            space: Some("billing".into()),
            ..terminal("p4")
        },
    ];
    host
}

fn found(query: &str) -> Vec<String> {
    let lines = ["p1", "p2", "p3", "p4"].map(line).to_vec();
    filter_lines(lines, &[host()], query, &str::to_owned)
        .into_iter()
        .map(|line| line.row.identity.pane)
        .collect()
}

#[test]
fn issue_1930_the_filter_finds_titles_and_terminal_pane_and_tab_names() {
    assert_eq!(found("1234"), ["p1"]);
    assert_eq!(found("3754 finalize"), ["p2"]);
    assert_eq!(found("api"), ["p3"]);
    assert_eq!(found("deploy billing"), ["p4"]);
    assert!(found("1234 deploy").is_empty());
}

#[test]
fn the_filter_finds_the_folder_the_address_and_the_program() {
    assert_eq!(found("yebisu").len(), 4);
    assert_eq!(found("p3"), ["p3"]);
    assert_eq!(found("claude pro-dev office").len(), 3);
}

/// A Japanese keyboard types letters and digits in full width.
#[test]
fn a_full_width_query_finds_the_same() {
    assert_eq!(found("１２３４"), ["p1"]);
    assert_eq!(found("ＡＰＩ"), ["p3"]);
}
