//! What one core's list becomes in the sidebar, read as the status poll
//! keeps it: which terminals are agents, what they are called and how they
//! count (herdr-app's reports about its Agents panel).
use super::{
    doc_rows::{A, readable, session, space, tab},
    *,
};
use crate::{
    core::{SessionInfo, status::StatusMailbox},
    shell::sidebar::{
        agent_icon::AgentIcon,
        model::{AgentLine, SpaceEntry},
    },
};
use serde_json::{Value, json};
use sheprd_core_client::wire::Terminal;

/// The `terminals` (JSON, live unless they say otherwise) of one list.
fn wire(terminals: &[Value]) -> Vec<Terminal> {
    terminals
        .iter()
        .map(|fields| {
            let mut value = json!({"state": "live"});
            if let (Some(all), Some(fields)) = (value.as_object_mut(), fields.as_object()) {
                all.extend(fields.clone());
            }
            serde_json::from_value(value).unwrap_or_else(|e| panic!("wire terminal: {e}"))
        })
        .collect()
}

/// The rows of `default` on pro-dev after a list of `terminals`.
pub(super) fn draw_in(
    catalog: &[SessionInfo],
    state: &SidebarState,
    terminals: &[Value],
) -> (Vec<SpaceEntry>, Vec<AgentLine>) {
    let mailbox = StatusMailbox::default();
    let statuses = mailbox.note_now(&wire(terminals));
    let published = rows::Published {
        current: "default",
        catalog,
        statuses: &statuses,
        facts: &[("default".to_owned(), mailbox.facts())].into(),
    };
    let (spaces, lines, _) = rows::content(("pro-dev", 1), published, state);
    (spaces, lines)
}

/// Every terminal in one tab.
pub(super) fn draw(terminals: &[Value]) -> Vec<AgentLine> {
    let mailbox = StatusMailbox::default();
    let statuses = mailbox.note_now(&wire(terminals));
    let catalog = rows::bootstrap_catalog("default", &statuses);
    draw_in(&catalog, &SidebarState::default(), terminals).1
}

fn names(lines: &[AgentLine]) -> Vec<(&str, &str)> {
    lines
        .iter()
        .map(|line| (line.row.identity.pane.as_str(), line.shown.as_str()))
        .collect()
}

fn states(lines: &[AgentLine]) -> Vec<(&str, SidebarStatus)> {
    lines
        .iter()
        .map(|line| (line.row.identity.pane.as_str(), line.row.status))
        .collect()
}

/// Space alpha of the document, with one tab for each of `tabs`.
fn alpha(tabs: &[&[&str]]) -> [SessionInfo; 1] {
    let tabs = tabs
        .iter()
        .enumerate()
        .map(|(at, panes)| {
            let mut tab = tab(&format!("tb{}", at + 1), panes);
            tab.auto_name = true;
            tab
        })
        .collect::<Vec<_>>();
    let doc = readable(vec![space(A, "alpha", tabs)], None, &[]);
    [session("default", Vec::new(), Some(doc))]
}

#[test]
fn issue_1881_two_agents_of_one_kind_are_told_apart_by_their_names() {
    let hermes = |address: &str, name: &str| json!({"address": address, "name": name, "status": {"app": "hermes", "state": "idle"}});
    let lines = draw(&[hermes("t7", "replicante"), hermes("t8", "main")]);
    assert_eq!(names(&lines), [("t7", "replicante"), ("t8", "main")]);
}

#[test]
fn issue_1296_a_helper_with_its_own_tab_keeps_its_row_and_its_state() {
    let agent = |address: &str, parent: Option<&str>, state: &str| json!({"address": address, "parent": parent, "status": {"app": "claude", "state": state}});
    let catalog = alpha(&[&["t1"], &["t2"]]);
    let state = SidebarState::default();
    let list = [
        agent("t1", None, "idle"),
        agent("t2", Some("t1"), "done"),
        agent("t3", Some("t1"), "working"),
    ];
    let (_, lines) = draw_in(&catalog, &state, &list);
    let child = &lines[1].row;
    assert_eq!(
        (child.identity.pane.as_str(), child.status, child.tab),
        ("t2", SidebarStatus::Done, 2)
    );
    assert!(lines[1].space_id.is_some());
    // Only the helper without a tab stands below its parent.
    assert_eq!(lines[2].row.tab, 0);
    let list = [
        agent("t1", None, "idle"),
        agent("t2", Some("t1"), "working"),
    ];
    let (_, lines) = draw_in(&catalog, &state, &list);
    assert_eq!(
        states(&lines),
        [("t1", SidebarStatus::Idle), ("t2", SidebarStatus::Working)],
        "a helper with its own tab does not make its parent work"
    );
}

#[test]
fn issue_534_a_helper_with_a_pane_has_one_row_and_counts_once() {
    let tabs = [&[&["t1", "t2"][..]][..], &[&["t1"], &["t2"]], &[&["t1"]]];
    for (tabs, parent) in tabs
        .into_iter()
        .flat_map(|tabs| [(tabs, "working"), (tabs, "idle")])
    {
        let list = [
            json!({"address": "t1", "status": {"app": "claude", "state": parent}}),
            json!({"address": "t2", "parent": "t1",
                "status": {"app": "claude", "state": "blocked"}}),
        ];
        let (spaces, lines) = draw_in(&alpha(tabs), &SidebarState::default(), &list);
        assert_eq!(lines.len(), 2, "one row each: {tabs:?} {parent}");
        let needs = lines
            .iter()
            .filter(|line| line.row.status == SidebarStatus::NeedsYou)
            .map(|line| line.row.identity.pane.as_str())
            .collect::<Vec<_>>();
        assert_eq!(needs, ["t2"], "{tabs:?} {parent}");
        assert!(spaces[0].needs_you, "{tabs:?} {parent}");
    }
}

#[test]
fn issue_773_an_agent_that_quit_leaves_the_list() {
    let shell = json!({"pid": 9, "name": "zsh", "argv": ["-zsh"]});
    let agy = |foreground: Option<Value>| {
        let mut terminal = json!({"address": "t1", "pid": 7, "argv": ["/bin/zsh", "-l"],
            "status": {"app": "agy", "state": "idle"}});
        if let Some(foreground) = foreground {
            terminal["foreground"] = foreground;
        }
        draw(&[terminal])
    };
    let running = agy(Some(json!({"pid": 9, "name": "agy", "argv": ["agy"]})));
    assert_eq!(running.len(), 1);
    assert_eq!(running[0].row.icon, AgentIcon::Antigravity);
    assert!(agy(Some(shell)).is_empty(), "back at the shell's prompt");
    // A shell that runs the agent as a script is not at its prompt, and a
    // host that names no foreground says nothing about it.
    let script = json!({"pid": 9, "name": "bash", "argv": ["bash", "agent.sh"]});
    assert_eq!(agy(Some(script)).len(), 1);
    assert_eq!(agy(None).len(), 1);
}
