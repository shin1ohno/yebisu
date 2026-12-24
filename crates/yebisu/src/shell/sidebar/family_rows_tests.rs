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
