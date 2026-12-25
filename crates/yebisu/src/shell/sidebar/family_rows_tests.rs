//! AGENTS as families: what the rules in `yebisu_parity::family` make of a
//! host's terminals, their pins aside (Herdr 2 has none).
use super::{
    super::{model::HostLink, terminals::HostTerminal},
    *,
};
use SidebarStatus::{Idle, NeedsYou, NoStatus, Working};

fn terminal(pane: &str, parent: Option<&str>, status: SidebarStatus) -> HostTerminal {
    HostTerminal {
        pane: pane.into(),
        parent: parent.map(str::to_owned),
        status,
        name: String::new(),
        title: format!("title of {pane}"),
        program: "claude".into(),
        folder: "/src".into(),
        space: None,
        tab: 0,
        tab_name: String::new(),
    }
}

/// A connected host with `terminals`, and its agents in their order.
fn host(name: &str, terminals: Vec<HostTerminal>) -> (HostEntry, Vec<AgentLine>) {
    let mut entry = HostEntry::new(name, HerdrKind::Herdr2, HostLink::Connected);
    let mut lines = terminals
        .iter()
        .filter(|terminal| terminal.status.is_agent())
        .map(|terminal| AgentLine {
            shown: terminal.title.clone(),
            space: None,
            space_id: None,
            tab_name: None,
            notes: Default::default(),
            row: AgentRow {
                identity: AgentIdentity {
                    host: name.into(),
                    kind: HerdrKind::Herdr2,
                    pane: terminal.pane.clone(),
                },
                name: terminal.title.clone(),
                tab: 0,
                status: terminal.status,
                received: 0,
                icon: AgentIcon::Generic,
            },
        })
        .collect::<Vec<_>>();
    lines.sort_by_key(|line| line.row.status.rank());
    entry.agents = lines.clone();
    entry.terminals = terminals;
    (entry, lines)
}

fn drawn(rows: &[FamilyRow]) -> Vec<(&str, usize)> {
    rows.iter()
        .map(|row| (row.line.row.identity.pane.as_str(), row.depth))
        .collect()
}

#[test]
fn a_helper_is_under_its_parent_and_moves_it_to_needs_you() {
    let (entry, lines) = host(
        "pro-dev",
        vec![
            terminal("t1", None, Idle),
            terminal("t2", None, Working),
            terminal("t3", Some("t1"), NeedsYou),
        ],
    );
    let rows = families(
        &[entry],
        lines,
        ("", &str::to_owned),
        &SidebarState::default(),
    );
    assert_eq!(drawn(&rows), [("t1", 0), ("t3", 1), ("t2", 0)]);
    assert_eq!(
        (rows[0].helpers, rows[0].helper_status),
        (1, Some(NeedsYou))
    );
    assert_eq!(rows[0].line.row.status, Idle, "its own status stays");
    assert_eq!(
        fold_label(&rows[0]),
        "Hide 1 helper of title of t1, at least one needs you"
    );
}

/// A shell an agent started shows under it; a shell of its own does not.
#[test]
fn a_plain_shell_is_listed_only_under_the_agent_that_started_it() {
    let (entry, lines) = host(
        "pro-dev",
        vec![
            terminal("t1", None, Working),
            terminal("t2", Some("t1"), NoStatus),
            terminal("t3", None, NoStatus),
            terminal("t4", Some("t3"), NoStatus),
        ],
    );
    let rows = families(
        &[entry],
        lines,
        ("", &str::to_owned),
        &SidebarState::default(),
    );
    assert_eq!(drawn(&rows), [("t1", 0), ("t2", 1)]);
    assert_eq!(rows[1].line.shown, "title of t2");
}

#[test]
fn a_circle_of_parents_loses_no_row() {
    let (entry, lines) = host(
        "pro-dev",
        vec![
            terminal("t1", Some("t3"), Working),
            terminal("t2", Some("t1"), Working),
            terminal("t3", Some("t2"), Working),
            terminal("t4", Some("gone"), Working),
        ],
    );
    let rows = families(
        &[entry],
        lines,
        ("", &str::to_owned),
        &SidebarState::default(),
    );
    let mut panes = drawn(&rows)
        .into_iter()
        .map(|(pane, _)| pane)
        .collect::<Vec<_>>();
    panes.sort_unstable();
    assert_eq!(panes, ["t1", "t2", "t3", "t4"]);
}

/// Two hosts, and two spaces of one host, use the same addresses.
#[test]
fn a_helper_never_goes_under_another_hosts_or_spaces_agent() {
    let (one, first) = host("one", vec![terminal("t1", None, Working)]);
    let (two, second) = host(
        "two",
        vec![
            terminal("t2", Some("t1"), Working),
            terminal("space-1\0t1", None, Working),
        ],
    );
    let lines = first.into_iter().chain(second).collect();
    let rows = families(
        &[one, two],
        lines,
        ("", &str::to_owned),
        &SidebarState::default(),
    );
    assert!(rows.iter().all(|row| row.depth == 0), "{:?}", drawn(&rows));
}

#[test]
fn folded_helpers_leave_the_list_until_a_query_names_one() {
    let (entry, lines) = host(
        "pro-dev",
        vec![
            terminal("t1", None, Working),
            terminal("t2", Some("t1"), Idle),
            terminal("t3", None, Working),
        ],
    );
    let hosts = [entry];
    let mut state = SidebarState::default();
    let parent = lines
        .iter()
        .find(|line| line.row.identity.pane == "t1")
        .map(|line| line.row.identity.clone())
        .unwrap_or_else(|| panic!("t1"));
    state.toggle_family(&parent);
    let rows = families(&hosts, lines.clone(), ("", &str::to_owned), &state);
    assert_eq!(drawn(&rows), [("t1", 0), ("t3", 0)]);
    assert!(rows[0].folded);
    assert_eq!(rows[0].helpers, 1);
    // The parent stays for the helper that matches; the others go.
    let rows = families(&hosts, lines.clone(), ("title t2", &str::to_owned), &state);
    assert_eq!(drawn(&rows), [("t1", 0), ("t2", 1)]);
    state.forget_host("pro-dev");
    assert_eq!(
        families(&hosts, lines, ("", &str::to_owned), &state).len(),
        3
    );
}

/// Under headings a helper stays with the agent that started it, also when
/// its own row would have another heading.
#[test]
fn headings_keep_a_helper_under_its_parent() {
    let (mut entry, mut lines) = host(
        "pro-dev",
        vec![
            terminal("t1", None, Idle),
            terminal("t2", None, Working),
            terminal("t3", Some("t1"), Working),
        ],
    );
    for line in &mut lines {
        let space = if line.row.identity.pane == "t1" {
            "billing"
        } else {
            "docs"
        };
        line.space = Some(space.into());
    }
    entry.agents = lines.clone();
    let hosts = [entry];
    let rows = families(
        &hosts,
        lines,
        ("", &str::to_owned),
        &SidebarState::default(),
    );
    let shown = |by| {
        let name = |host: &str| HostName::new(host);
        grouped(rows.clone(), by, &hosts, name)
            .into_iter()
            .map(|(heading, rows)| {
                let rows = drawn(&rows);
                (
                    heading.is_some(),
                    rows.into_iter()
                        .map(|(pane, depth)| format!("{pane}/{depth}"))
                        .collect::<Vec<_>>()
                        .join(" "),
                )
            })
            .collect::<Vec<_>>()
    };
    let mut by_space = shown(AgentGroups::Space);
    by_space.sort();
    assert_eq!(
        by_space,
        [(true, "t1/0 t3/1".to_owned()), (true, "t2/0".to_owned())]
    );
    for by in [AgentGroups::None, AgentGroups::Machine] {
        let all = shown(by);
        assert_eq!(all.len(), 1, "{all:?}");
        assert!(all[0].1.contains("t1/0 t3/1"), "{all:?}");
    }
}

/// The families of `studio` after its core listed `terminals`, of which `t1`
/// alone has a tab; with `pinned`, that one is pinned.
fn listed(terminals: serde_json::Value, pinned: Option<&str>) -> Vec<FamilyRow> {
    use crate::{
        core::{SessionInfo, status::StatusMailbox},
        shell::{herdr2_frame::session, sidebar::pins::CorePins},
    };
    let mailbox = StatusMailbox::default();
    let list = serde_json::from_value::<Vec<sheprd_core_client::wire::Terminal>>(terminals);
    let list = list.unwrap_or_else(|error| panic!("terminals: {error}"));
    let statuses = mailbox.note_now(&list);
    let state = SidebarState::default();
    let known = list
        .iter()
        .map(|terminal| (terminal.address.clone(), Some(&*terminal.address) == pinned))
        .collect();
    let pins = CorePins {
        core_id: "c0ffee".into(),
        terminals: known,
    };
    state.take_core_pins([(("studio".to_owned(), "default".to_owned()), pins)].into());
    let catalog = SessionInfo {
        name: "default".into(),
        tabs: Vec::new(),
        confirmed: true,
        core_id: None,
        statuses: Vec::new(),
        created: 0,
        doc: None,
    };
    let mut entry = HostEntry::new("studio", HerdrKind::Herdr2, HostLink::Connected);
    entry.generation = 1;
    let published = session::Published {
        current: "default",
        catalog: &[catalog],
        statuses: &statuses,
        facts: &[("default".to_owned(), mailbox.facts())].into(),
    };
    let hosts = [session::describe(entry, published, &[], &state)];
    let lines = state.ordered_agents(&hosts);
    families(&hosts, lines, ("", &str::to_owned), &state)
}

fn named(rows: &[FamilyRow]) -> Vec<(&str, usize)> {
    rows.iter()
        .map(|row| (row.line.shown.as_str(), row.depth))
        .collect()
}

/// herdr-app issue 2118: a pinned helper has one row, with its own helpers
/// below it, and its agent neither lists it nor counts what waits there.
#[test]
fn issue_2118_a_pinned_helper_and_its_helpers_are_drawn_once() {
    let agent = |address: &str, parent: Option<&str>, state: &str, title: &str| {
        serde_json::json!({"address": address, "state": "live", "parent": parent,
            "status": {"app": "claude", "state": state, "title": title}})
    };
    let list = serde_json::json!([
        agent("t1", None, "working", "lead"),
        agent("t2", Some("t1"), "working", "helper"),
        agent("t3", Some("t2"), "blocked", "grandchild"),
    ]);
    let rows = listed(list.clone(), Some("t2"));
    assert_eq!(
        named(&rows),
        [("helper", 0), ("grandchild", 1), ("lead", 0)]
    );
    let lead = &rows[2];
    assert_eq!((lead.helpers, lead.helper_status), (0, None));
    assert_eq!(
        lead.line.row.status, Working,
        "not what the helper waits for"
    );
    assert_eq!(rows[0].helper_status, Some(NeedsYou));
    // Without the pin all three are one family.
    let rows = listed(list, None);
    assert_eq!(
        named(&rows),
        [("lead", 0), ("helper", 1), ("grandchild", 2)]
    );
    assert_eq!(rows[0].helper_status, Some(NeedsYou));
}

/// herdr-app issue 2068: a helper stays under its agent, by the name of its
/// program, when that agent begins another session.
#[test]
fn issue_2068_a_helper_stays_under_an_agent_that_begins_anew() {
    for (title, session) in [("Fix login", "one"), ("Next task", "two")] {
        let argv = ["claude", "--resume", session];
        let rows = listed(
            serde_json::json!([
                {"address": "t9", "state": "live", "status": {"app": "pi", "state": "blocked"}},
                {"address": "t1", "state": "live", "foreground": {"pid": 1, "argv": argv},
                 "status": {"app": "claude", "state": "idle", "title": title}},
                {"address": "t7", "state": "live", "parent": "t1", "argv": ["codex"],
                 "status": {"app": "", "state": "working", "title": ""}},
            ]),
            None,
        );
        assert_eq!(named(&rows), [("pi", 0), (title, 0), ("codex", 1)]);
        assert!(rows[1].helpers == 1 && rows[2].last);
    }
}
