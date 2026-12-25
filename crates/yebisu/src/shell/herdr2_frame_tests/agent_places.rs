//! Which row an agent counts in: the space that holds its tab. A core also
//! lists terminals in no tab, and those of the machines it added (`box/t7`):
//! they mark no space row, and an agent whose own host is connected here too
//! has one AGENTS row.
use super::{
    doc_rows::{A, readable, session, space, tab},
    *,
};
use crate::{
    core::{Session, SessionInfo},
    live::Live,
    shell::{
        herdr2_frame::sidebar::{Processes, drop_relisted, drop_relisted_terminals, herdr2_hosts},
        sidebar::{
            accessibility_name,
            model::{AgentLine, HostEntry, SpaceEntry},
        },
        single_pane::Mailbox,
    },
};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

fn content(catalog: &[SessionInfo], statuses: &[CoreStatus]) -> (Vec<SpaceEntry>, Vec<AgentLine>) {
    let state = SidebarState::default();
    rows::catalog_content("pro-dev", 1, "default", catalog, statuses, &state)
}

/// Each row's name, dot and Needs you tag.
fn marks(spaces: &[SpaceEntry]) -> Vec<(&str, SidebarStatus, bool)> {
    spaces
        .iter()
        .map(|space| (space.name.as_str(), space.dot, space.needs_you))
        .collect()
}

/// The owner's report: `default` holds one plain shell, and an agent of
/// another machine waits for an answer.
#[test]
fn another_machines_agent_marks_no_space_row() {
    let doc = readable(
        vec![space(A, "alpha", vec![tab("tb1", &["t1"])])],
        None,
        &["t9"],
    );
    let catalog = [session("default", vec![tab("t9", &["t9"])], Some(doc))];
    let statuses = [
        raw("t1", Some("done")),
        raw("t9", None),
        raw("box/t7", Some("blocked")),
    ];
    let (spaces, lines) = content(&catalog, &statuses);
    assert_eq!(
        marks(&spaces),
        [
            ("alpha", SidebarStatus::Done, false),
            ("default", SidebarStatus::NoStatus, false),
        ]
    );
    // It stays in AGENTS, placed by its machine instead of a space.
    let other = lines
        .iter()
        .find(|line| line.row.identity.pane == "box/t7")
        .unwrap_or_else(|| panic!("the other machine's agent"));
    assert_eq!(other.space_id, None);
    let host = crate::hosts::HostName::new("pro-dev");
    assert_eq!(other.place(&host), "box · pro-dev");
    assert_eq!(
        accessibility_name(&other.row, &host),
        "agent box/t7, Needs you, pane box/t7, pro-dev, Herdr 2"
    );
}

#[test]
fn an_ipad_only_tab_marks_default_while_a_document_space_is_drawn() {
    let doc = readable(
        vec![space(A, "alpha", vec![tab("tb1", &["t1"])])],
        Some(A),
        &["t8", "t9"],
    );
    // The session's own tabs are the drawn space's.
    let catalog = [session("default", vec![tab("tb1", &["t1"])], Some(doc))];
    let (spaces, lines) = content(&catalog, &[raw("t9", Some("blocked"))]);
    assert_eq!(
        marks(&spaces),
        [
            ("alpha", SidebarStatus::NoStatus, false),
            ("default", SidebarStatus::NeedsYou, true),
        ]
    );
    assert_eq!(lines[0].space_id.as_deref(), Some("default"));
    assert_eq!(lines[0].row.tab, 2);
}

#[test]
fn another_machines_terminal_open_in_a_tab_marks_that_tabs_space() {
    let doc = readable(
        vec![space(A, "alpha", vec![tab("tb1", &["box/t3"])])],
        None,
        &["box/t7"],
    );
    let catalog = [session(
        "default",
        vec![tab("box/t7", &["box/t7"])],
        Some(doc),
    )];
    let statuses = [raw("box/t3", Some("error")), raw("box/t7", Some("blocked"))];
    assert_eq!(
        marks(&content(&catalog, &statuses).0),
        [
            ("alpha", SidebarStatus::Error, false),
            ("default", SidebarStatus::NeedsYou, true),
        ]
    );
}

#[test]
fn an_agent_in_no_tab_is_placed_by_its_host_alone() {
    let doc = readable(
        vec![space(A, "alpha", vec![tab("tb1", &["t1"])])],
        None,
        &["t9"],
    );
    for catalog in [
        [session("default", vec![tab("t9", &["t9"])], Some(doc))],
        [session("default", vec![tab("t9", &["t9"])], None)],
    ] {
        let statuses = [raw("t5", Some("working")), raw("box/t7", Some("blocked"))];
        let (spaces, lines) = content(&catalog, &statuses);
        assert!(
            marks(&spaces)
                .iter()
                .all(|(_, dot, needs)| *dot == SidebarStatus::NoStatus && !needs),
            "{spaces:?}"
        );
        assert_eq!(lines.len(), 2);
        let host = crate::hosts::HostName::new("pro-dev");
        assert_eq!(lines[0].place(&host), "pro-dev");
    }
}

/// A connected host whose session listed `terminals` (address, state,
/// process).
fn listing(host: &str, terminals: &[(&str, Option<&str>, Option<i32>)]) -> TerminalView {
    let core = Session::start(
        host.into(),
        1,
        Arc::new(Mutex::new(Live::default())),
        || Err(crate::Error::Ssh("fixture: never connects".into())),
        None,
        Mailbox::detached(),
    )
    .unwrap_or_else(|e| panic!("session: {e}"));
    let statuses = terminals
        .iter()
        .map(|(address, state, _)| raw(address, *state))
        .collect();
    let pids = terminals
        .iter()
        .filter_map(|(address, _, pid)| Some((*address, (*pid)?)))
        .collect::<Vec<_>>();
    core.statuses_mailbox().publish_pids(&pids);
    core.statuses_mailbox().publish(statuses);
    let mut terminal = TerminalView {
        core_mode: true,
        core: Some(core),
        ..TerminalView::default()
    };
    terminal.reconnect.target = host.into();
    terminal.live.connected = true;
    terminal
}

fn agents(hosts: &[HostEntry]) -> Vec<(String, String)> {
    let mut agents = hosts
        .iter()
        .flat_map(|host| {
            host.agents
                .iter()
                .map(|line| (host.host.clone(), line.row.identity.pane.clone()))
        })
        .collect::<Vec<_>>();
    agents.sort();
    agents
}

#[test]
fn an_agent_whose_own_host_is_connected_has_one_row() {
    let state = SidebarState::default();
    let blocked = Some("blocked");
    let owner = || listing("work-pro", &[("t7", blocked, Some(51611))]);
    let rows = |relisted: Option<i32>, owner: TerminalView| {
        let hidden = BTreeMap::from([("work-pro".to_owned(), owner)]);
        let shown = listing(
            "pro-dev",
            &[("t1", None, Some(7)), ("box/t7", blocked, relisted)],
        );
        agents(&herdr2_hosts(&state, &shown, &hidden))
    };
    let own = ("work-pro".to_owned(), "t7".to_owned());
    let relisted = ("pro-dev".to_owned(), "box/t7".to_owned());
    assert_eq!(rows(Some(51611), owner()), std::slice::from_ref(&own));
    // The same number on another machine is another terminal, and without a
    // process nothing says they are the same.
    for process in [Some(4), None] {
        assert_eq!(
            rows(process, owner()),
            [relisted.clone(), own.clone()],
            "{process:?}"
        );
    }
    // Its own host shows no agent while it is not connected.
    let mut offline = owner();
    offline.live.connected = false;
    assert_eq!(rows(Some(51611), offline), [relisted]);
}

/// A connected host that shows `default`, with the rows of `catalog`.
fn entry(name: &str, catalog: &[SessionInfo], statuses: &[CoreStatus]) -> HostEntry {
    rows::host_entry(
        HostEntry::new(name, HerdrKind::Herdr2, HostLink::Connected),
        "default",
        (catalog, &[]),
        statuses,
        &SidebarState::default(),
    )
}

/// `box/t7` on pro-dev and `t7` on work-pro are one process.
fn one_process() -> Processes {
    let listed = |address: &str| {
        let pids = BTreeMap::from([(address.to_owned(), 51611)]);
        ("default".to_owned(), pids)
    };
    Processes::from([
        ("pro-dev".to_owned(), listed("box/t7")),
        ("work-pro".to_owned(), listed("t7")),
    ])
}

#[test]
fn an_agent_open_in_a_tab_keeps_its_row_there() {
    let opened = [session("default", vec![tab("a", &["box/t7"])], None)];
    let own = [session("default", vec![tab("a", &["t7"])], None)];
    let mut hosts = [
        entry("pro-dev", &opened, &[raw("box/t7", Some("blocked"))]),
        entry("work-pro", &own, &[raw("t7", Some("blocked"))]),
    ];
    drop_relisted(&mut hosts, &one_process());
    assert_eq!(agents(&hosts).len(), 2);
}

/// Search lists a shell once: at its own host, unless it is open in a tab of
/// the host that lists it too.
#[test]
fn a_shell_whose_own_host_is_connected_is_found_once() {
    let shells = |opened: &[&str]| {
        let mut tabs = vec![tab("a", &["t1"])];
        if !opened.is_empty() {
            tabs.push(tab("b", opened));
        }
        let catalog = [session("default", tabs, None)];
        let own = [session("default", vec![tab("a", &["t7"])], None)];
        let mut hosts = [
            entry("pro-dev", &catalog, &[raw("t1", None), raw("box/t7", None)]),
            entry("work-pro", &own, &[raw("t7", None)]),
        ];
        drop_relisted_terminals(&mut hosts, &one_process());
        hosts.map(|host| {
            let panes = host.terminals.into_iter().map(|terminal| terminal.pane);
            panes.collect::<Vec<_>>()
        })
    };
    assert_eq!(shells(&[]), [vec!["t1"], vec!["t7"]]);
    assert_eq!(shells(&["box/t7"]), [vec!["t1", "box/t7"], vec!["t7"]]);
}

/// Another session's core has its own machines: its `box/t7` is not the one
/// whose process the shown session listed.
#[test]
fn an_agent_of_a_session_not_shown_keeps_its_row() {
    let mut other = session("space-1", Vec::new(), None);
    other.statuses = vec![raw("box/t7", Some("working"))];
    let catalog = [session("default", vec![tab("a", &["t1"])], None), other];
    let own = [session("default", vec![tab("a", &["t7"])], None)];
    let mut hosts = [
        entry("pro-dev", &catalog, &[raw("box/t7", Some("blocked"))]),
        entry("work-pro", &own, &[raw("t7", Some("blocked"))]),
    ];
    assert_eq!(agents(&hosts).len(), 3);
    drop_relisted(&mut hosts, &one_process());
    assert_eq!(
        agents(&hosts),
        [
            ("pro-dev".to_owned(), "space-1\0box/t7".to_owned()),
            ("work-pro".to_owned(), "t7".to_owned()),
        ]
    );
}

#[test]
fn a_name_only_a_dropped_row_shared_has_no_suffix() {
    let claude = |address: &str| {
        let mut status = raw(address, Some("blocked"));
        if let Some(status) = &mut status.status {
            status.title = "claude".into();
        }
        status
    };
    let catalog = [session("default", vec![tab("a", &["t1"])], None)];
    let own = [session("default", vec![tab("a", &["t7"])], None)];
    let mut hosts = [
        entry("pro-dev", &catalog, &[claude("t1"), claude("box/t7")]),
        entry("work-pro", &own, &[claude("t7")]),
    ];
    assert_eq!(hosts[0].agents[0].shown, "claude · tab 1 · pane t1");
    drop_relisted(&mut hosts, &one_process());
    let shown = hosts[0].agents.iter().map(|line| line.shown.as_str());
    assert_eq!(shown.collect::<Vec<_>>(), ["claude"]);
}

/// herdr-app#1702: a plain shell on a machine only the host's core can reach
/// has a row under that host; an agent there is in AGENTS already.
#[test]
fn issue_1702_a_plain_terminal_of_a_via_machine_is_under_its_host() {
    let catalog = [session("default", vec![tab("t1", &["t1"])], None)];
    let statuses = [
        raw("t1", None),
        raw("boss/t51", None),
        raw("boss/t52", Some("working")),
    ];
    let host = entry("pro-dev", &catalog, &statuses);
    let machines = (host.machine_terminals.iter())
        .map(|row| (row.host.as_str(), row.machine.as_str(), row.name()))
        .collect::<Vec<_>>();
    assert_eq!(machines, [("pro-dev", "boss", "boss/t51".into())]);
    assert_eq!(host.agents.len(), 1);
    assert_eq!(host.agents[0].row.identity.pane, "boss/t52");
    assert_eq!(
        marks(&host.spaces),
        [("default", SidebarStatus::NoStatus, false)]
    );
    // Open in a tab here, it has that tab.
    let open = [session(
        "default",
        vec![tab("a", &["t1", "boss/t51"])],
        None,
    )];
    assert!(
        entry("pro-dev", &open, &statuses)
            .machine_terminals
            .is_empty()
    );
}
