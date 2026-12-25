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

/// A live terminal that reported nothing, with what runs in it.
fn silent(address: &str, argv: &[&str]) -> Value {
    json!({"address": address, "argv": ["zsh"],
        "foreground": {"pid": 77, "name": argv[0], "argv": argv}})
}

/// Each agent of the list as `address: name (icon, status)`.
fn agents(terminals: &[Value]) -> Vec<String> {
    let lines = draw(terminals);
    let line = |line: &AgentLine| {
        let (row, shown) = (&line.row, &line.shown);
        let (pane, icon) = (&row.identity.pane, row.icon);
        format!("{pane}: {shown} ({icon:?}, {})", row.status.label())
    };
    lines.iter().map(line).collect()
}

#[test]
fn issue_1711_a_running_cursor_agent_is_listed_without_a_report() {
    let list = [
        silent("t8", &["zsh"]),
        silent("t9", &["/usr/local/bin/cursor-agent"]),
    ];
    assert_eq!(agents(&list), ["t9: cursor (Cursor, Unknown)"]);
}

#[test]
fn issue_1131_copilot_on_another_machine_is_listed() {
    let list = [silent("sbx/t1", &["copilot"]), silent("sbx/t2", &["-zsh"])];
    assert_eq!(agents(&list), ["sbx/t1: copilot (Copilot, Unknown)"]);
}

#[test]
fn issue_921_gemini_is_listed_beside_an_agent_that_reports() {
    let claude = json!({"address": "t1", "status": {"state": "working", "app": "claude-code"}});
    let list = [
        claude,
        silent("t2", &["gemini"]),
        silent("t3", &["-zsh"]),
        silent("t4", &["node", "/usr/local/bin/opencode"]),
    ];
    assert_eq!(
        agents(&list),
        [
            "t1: claude-code (Claude, Working)",
            "t2: gemini (Gemini, Unknown)",
            "t4: opencode (OpenCode, Unknown)"
        ]
    );
}

#[test]
fn issue_826_cursor_beside_a_shell_in_one_tab_is_the_only_agent() {
    let list = [
        silent("t1", &["/usr/local/bin/cursor-agent"]),
        silent("t2", &["-zsh"]),
    ];
    assert_eq!(agents(&list), ["t1: cursor (Cursor, Unknown)"]);
    // The space says so too, and its dot is not that of a waiting agent.
    let (spaces, _) = draw_in(&alpha(&[&["t1", "t2"]]), &SidebarState::default(), &list);
    assert_eq!(spaces[0].detail, "cursor · Unknown");
    assert!(!spaces[0].needs_you);
}

#[test]
fn issue_613_cursor_started_as_agent_is_listed() {
    let agent = [
        "/home/u/.local/bin/agent",
        "--use-system-ca",
        "/home/u/.local/share/cursor-agent/versions/1/index.js",
    ];
    let list = [
        silent("t1", &agent),
        silent("t2", &["agent", "--serve"]),
        silent("t3", &["zsh"]),
    ];
    assert_eq!(agents(&list), ["t1: cursor (Cursor, Unknown)"]);
}

#[test]
fn issue_98_only_known_agents_are_listed_without_a_report() {
    let claude = json!({"address": "t8", "status": {"state": "working", "app": "claude-code"}});
    let list = [
        silent("t5", &["cursor-agent"]),
        silent("t6", &["zsh"]),
        silent("t7", &["vim", "claude"]),
        claude,
    ];
    let state = SidebarState::default();
    let host = connected_host(
        "pro-dev",
        &StatusMailbox::default().note_now(&wire(&list)),
        &state,
    );
    let shown = crate::shell::sidebar::model::agents_list(&[host]);
    assert_eq!(
        states(&shown),
        [
            ("t8", SidebarStatus::Working),
            ("t5", SidebarStatus::Unknown)
        ]
    );
    assert_eq!(shown[1].row.icon, AgentIcon::Cursor);
}

#[test]
fn issue_343_an_agent_that_takes_its_report_back_stays_while_it_runs() {
    let list = |status: Value, program: &str| {
        let mut terminal = silent("t15", &[program]);
        terminal["status"] = status;
        agents(&[terminal])
    };
    let idle = json!({"app": "claude", "state": "idle"});
    assert_eq!(list(idle, "claude"), ["t15: claude (Claude, Idle)"]);
    assert_eq!(
        list(Value::Null, "claude"),
        ["t15: claude (Claude, Unknown)"]
    );
    assert!(list(Value::Null, "zsh").is_empty());
}

#[test]
fn issue_1298_a_finished_agent_is_not_done_while_its_helper_works() {
    let agent = |address: &str, parent: Option<&str>, state: &str| json!({"address": address, "parent": parent, "status": {"app": "claude", "state": state}});
    let (catalog, state) = (alpha(&[&["t1"]]), SidebarState::default());
    let parent = |helper: &str, own: &str| {
        let list = [agent("t1", None, own), agent("t2", Some("t1"), helper)];
        let (_, lines) = draw_in(&catalog, &state, &list);
        lines[0].row.status
    };
    assert_eq!(parent("working", "done"), SidebarStatus::Working);
    assert_eq!(parent("blocked", "done"), SidebarStatus::Working);
    assert_eq!(parent("idle", "done"), SidebarStatus::Done);
    assert_eq!(parent("working", "blocked"), SidebarStatus::NeedsYou);
    // A helper of a helper counts too, and a circle holds nothing back.
    let deep = [
        agent("t1", None, "done"),
        agent("t2", Some("t1"), "idle"),
        agent("t3", Some("t2"), "working"),
    ];
    let (_, lines) = draw_in(&catalog, &state, &deep);
    assert!(
        lines
            .iter()
            .all(|line| line.row.status == SidebarStatus::Working)
    );
    let circle = [
        agent("t5", Some("t6"), "done"),
        agent("t6", Some("t5"), "working"),
    ];
    let (_, lines) = draw_in(&catalog, &state, &circle);
    assert_eq!(
        states(&lines),
        [("t5", SidebarStatus::Done), ("t6", SidebarStatus::Working)]
    );
}

#[test]
fn issue_460_a_helper_without_a_pane_marks_its_parents_space() {
    let agent = |address: &str, parent: Option<&str>, state: &str| json!({"address": address, "parent": parent, "status": {"app": "claude", "state": state}});
    let mark = |list: &[Value]| {
        let (spaces, _) = draw_in(&alpha(&[&["t1"]]), &SidebarState::default(), list);
        (spaces[0].dot, spaces[0].needs_you)
    };
    let mut list = vec![agent("t1", None, "done"), agent("t9", None, "working")];
    assert_eq!(
        mark(&list),
        (SidebarStatus::Done, false),
        "t9 is nobody's helper"
    );
    list.push(agent("t5", Some("t1"), "working"));
    assert_eq!(mark(&list), (SidebarStatus::Working, false));
    list.push(agent("t6", Some("t5"), "blocked"));
    assert_eq!(mark(&list), (SidebarStatus::NeedsYou, true));
}

/// A plain shell that started the helper has no row, but its space has.
#[test]
fn a_helper_that_a_shell_started_counts_in_the_shells_space() {
    let list = [
        json!({"address": "t1"}),
        json!({"address": "t2", "parent": "t1", "status": {"state": "blocked"}}),
    ];
    let (spaces, lines) = draw_in(&alpha(&[&["t1"]]), &SidebarState::default(), &list);
    assert!(spaces[0].needs_you);
    let host = crate::hosts::HostName::new("pro-dev");
    assert_eq!(lines[0].place(&host), "alpha · pro-dev");
}

/// The name a client gave the terminal, then the one it was started with,
/// then what the agent says itself.
#[test]
fn issue_888_a_terminals_name_label_is_its_rows_name() {
    let claude = |address: &str, mut more: Value| {
        more["address"] = json!(address);
        more["status"] = json!({"app": "claude", "state": "idle"});
        more
    };
    let label = json!({"herdr.name": "Fix login"});
    let list = [
        claude("t1", json!({"name": "api", "labels": label})),
        claude(
            "t2",
            json!({"name": "docs", "labels": {"herdr.name": " \n"}}),
        ),
        claude("t3", json!({})),
    ];
    let lines = draw(&list);
    assert_eq!(
        names(&lines),
        [("t1", "Fix login"), ("t2", "docs"), ("t3", "claude")]
    );
}

#[test]
fn issue_488_claude_without_its_integration_is_an_agent() {
    let list = [
        silent("t1", &["/Users/me/.local/bin/claude"]),
        silent("t2", &["-zsh"]),
    ];
    assert_eq!(agents(&list), ["t1: claude (Claude, Unknown)"]);
    let (spaces, _) = draw_in(&alpha(&[&["t1", "t2"]]), &SidebarState::default(), &list);
    assert_eq!(spaces[0].detail, "claude · Unknown", "not No agent");
}

#[test]
fn issue_736_kimi_is_listed_without_a_report() {
    let list = [
        silent("t1", &["kimi"]),
        silent("t2", &["zsh"]),
        // Installed with Python, the process is the interpreter's.
        silent("t3", &["/usr/bin/python3.13", "/home/u/.local/bin/kimi"]),
    ];
    assert_eq!(
        agents(&list),
        [
            "t1: kimi · tab 1 · pane t1 (Kimi, Unknown)",
            "t3: kimi · tab 1 · pane t3 (Kimi, Unknown)"
        ]
    );
}

#[test]
fn issue_442_hermes_behind_its_launcher_is_not_a_shell() {
    let python = |address: &str, argv: &[&str]| {
        json!({"address": address, "argv": ["zsh"], "status": null,
            "foreground": {"pid": 5, "name": "python3.14", "argv": argv}})
    };
    let launcher = ["python3", "-I", "-c", "from hermes_cli import main; main()"];
    let list = [
        python("t7", &launcher),
        python("t8", &["python3", "build.py"]),
    ];
    assert_eq!(agents(&list), ["t7: hermes (Hermes, Unknown)"]);
}

/// The one between them ended; what it started still works for the first.
#[test]
fn a_helper_whose_parent_ended_counts_for_the_one_above() {
    let agent = |address: &str, parent: Option<&str>, state: &str| json!({"address": address, "parent": parent, "status": {"app": "claude", "state": state}});
    let (mailbox, state) = (StatusMailbox::default(), SidebarState::default());
    let list = |terminals: &[Value]| {
        let statuses = mailbox.note_now(&wire(terminals));
        let published = rows::Published {
            current: "default",
            catalog: &alpha(&[&["t1"]]),
            statuses: &statuses,
            facts: &[("default".to_owned(), mailbox.facts())].into(),
        };
        let (spaces, lines, _) = rows::content(("pro-dev", 1), published, &state);
        let states = states(&lines)
            .into_iter()
            .map(|(pane, status)| (pane.to_owned(), status))
            .collect::<Vec<_>>();
        (states, spaces[0].dot)
    };
    let (first, last) = (
        agent("t1", None, "done"),
        agent("t4", Some("t3"), "working"),
    );
    let working = |panes: &[&str]| {
        let row = |pane: &&str| ((*pane).to_owned(), SidebarStatus::Working);
        (panes.iter().map(row).collect(), SidebarStatus::Working)
    };
    let (second, third) = (
        agent("t2", Some("t1"), "idle"),
        agent("t3", Some("t2"), "idle"),
    );
    assert_eq!(
        list(&[first.clone(), second, third.clone(), last.clone()]),
        working(&["t1", "t2", "t3", "t4"])
    );
    // One after the other, and the core still names the ended one.
    assert_eq!(
        list(&[first.clone(), third, last.clone()]),
        working(&["t1", "t3", "t4"])
    );
    for _ in 0..2 {
        assert_eq!(list(&[first.clone(), last.clone()]), working(&["t1", "t4"]));
    }
    assert_eq!(list(&[first]).0, [("t1".to_owned(), SidebarStatus::Done)]);
}

/// The core keeps the last report of an agent that quit; what is started in
/// that shell afterwards is not the agent.
#[test]
fn the_next_program_in_the_shell_is_not_the_agent_that_quit() {
    let mailbox = StatusMailbox::default();
    let working = json!({"app": "opencode", "state": "working"});
    let list = |status: &Value, argv: &[&str]| {
        let mut terminal = silent("t1", argv);
        terminal["pid"] = json!(7);
        terminal["status"] = status.clone();
        let statuses = mailbox.note_now(&wire(&[terminal]));
        let app = statuses[0].status.as_ref().map(|status| status.app.clone());
        (app, core_status_to_sidebar(Some(&statuses[0])).label())
    };
    let agent = |app: &str, word| (Some(app.to_owned()), word);
    let none = (None, "No status");
    // Its first report comes some lists before its name does.
    let own = json!({"app": "mine", "state": "idle"});
    assert_eq!(list(&own, &["zsh"]), none);
    assert_eq!(list(&own, &["zsh"]), none);
    assert_eq!(list(&own, &["mine"]), agent("mine", "Idle"));
    assert_eq!(list(&working, &["opencode"]), agent("opencode", "Working"));
    assert_eq!(list(&working, &["-zsh"]), none);
    for program in ["npm", "vim", "-zsh", "cargo"] {
        assert_eq!(list(&working, &[program]), none, "{program}");
    }
    assert_eq!(list(&working, &["gemini"]), agent("gemini", "Unknown"));
    assert_eq!(list(&working, &["-zsh"]), none);
    // The same agent again, and a new report of any other.
    assert_eq!(list(&working, &["opencode"]), agent("opencode", "Working"));
    assert_eq!(list(&working, &["-zsh"]), none);
    assert_eq!(list(&own, &["mine"]), agent("mine", "Idle"));
}
