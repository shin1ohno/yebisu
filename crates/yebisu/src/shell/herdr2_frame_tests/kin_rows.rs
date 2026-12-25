//! What a Herdr 2 agent row is called and where it counts, from what its
//! host lists beside its status.
use super::{
    doc_rows::{A, readable, session, space, tab},
    *,
};
use crate::{
    core::{
        SessionInfo, TabInfo,
        kin::{Fact, Facts, SessionFacts},
    },
    shell::sidebar::{
        AgentRow,
        model::{AgentLine, SpaceEntry},
    },
};
use std::sync::Arc;

fn unnamed(id: &str, panes: &[&str]) -> TabInfo {
    TabInfo {
        label: "2".into(),
        auto_name: true,
        ..tab(id, panes)
    }
}

fn facts(entries: &[(&str, Fact)]) -> SessionFacts {
    let facts = entries
        .iter()
        .map(|(address, fact)| ((*address).to_owned(), fact.clone()))
        .collect::<Facts>();
    SessionFacts::from([("default".to_owned(), Arc::new(facts))])
}

fn content(
    catalog: &[SessionInfo],
    statuses: &[CoreStatus],
    facts: &SessionFacts,
) -> (Vec<SpaceEntry>, Vec<AgentLine>) {
    let published = rows::Published {
        current: "default",
        catalog,
        statuses,
        facts,
    };
    let state = SidebarState::default();
    let (spaces, lines, _) = rows::content(("pro-dev", 1), published, &state);
    (spaces, lines)
}

fn named(lines: &[AgentLine]) -> Vec<(&str, &str)> {
    lines
        .iter()
        .map(|line| (line.row.identity.pane.as_str(), line.shown.as_str()))
        .collect()
}

/// The name a person gave the tab comes first, as on the desktop, then what
/// the agent does; a tab that only has a number adds nothing.
#[test]
fn issue_1542_an_agent_alone_in_a_named_tab_shows_the_tabs_name() {
    let doc = readable(
        vec![space(
            A,
            "alpha",
            vec![
                TabInfo {
                    label: "VM switch".into(),
                    ..tab("tb1", &["t1"])
                },
                unnamed("tb2", &["t2"]),
            ],
        )],
        Some(A),
        &[],
    );
    let catalog = [session("default", Vec::new(), Some(doc))];
    let statuses = [raw("t1", Some("working")), raw("t2", Some("working"))];
    let (_, lines) = content(&catalog, &statuses, &SessionFacts::default());
    assert_eq!(
        named(&lines),
        [("t1", "VM switch · agent t1"), ("t2", "agent t2")]
    );
}

/// Two agents in one tab keep their own titles, named tab or not, on both
/// Herdrs.
#[test]
fn issue_695_agents_that_share_a_tab_show_their_own_titles() {
    let titled = |address: &str, title: &str| {
        let mut status = raw(address, Some("working"));
        if let Some(status) = &mut status.status {
            status.title = title.into();
        }
        status
    };
    let statuses = [
        titled("t1", "Fix login bug"),
        titled("t2", "Write release notes"),
    ];
    let expected = [("t1", "Fix login bug"), ("t2", "Write release notes")];
    let named_tab = TabInfo {
        label: "release".into(),
        ..tab("tb1", &["t1", "t2"])
    };
    for shared in [unnamed("tb1", &["t1", "t2"]), named_tab] {
        let doc = readable(vec![space(A, "alpha", vec![shared])], Some(A), &[]);
        let catalog = [session("default", Vec::new(), Some(doc))];
        let (_, lines) = content(&catalog, &statuses, &SessionFacts::default());
        assert_eq!(named(&lines), expected);
        assert!(lines.iter().all(|line| line.row.tab == 1));
    }

    let mut snapshot: sheprd_client::protocol::ClientShellSnapshot =
        serde_json::from_str(crate::mock_peer::SNAPSHOT).unwrap_or_else(|e| panic!("fixture: {e}"));
    let mut first = snapshot.agents[0].clone();
    first.title = Some("Fix login bug".into());
    let mut second = first.clone();
    second.pane_id = "w1:p9".into();
    second.title = Some("Write release notes".into());
    let mut pane = snapshot.panes[0].clone();
    pane.pane_id = second.pane_id.clone();
    pane.label = None;
    snapshot.panes[0].label = None;
    snapshot.panes.push(pane);
    let first_id = first.pane_id.clone();
    snapshot.agents = vec![first, second];
    let state = SidebarState::default();
    let (_, lines) = crate::shell::sidebar::model::snapshot_content("pro-dev", &snapshot, &state);
    assert_eq!(
        named(&lines),
        [
            (first_id.as_str(), "Fix login bug"),
            ("w1:p9", "Write release notes")
        ]
    );
}

/// An agent that reports no title is called by the title its terminal set,
/// not by its program, unless that title says no more than the program.
#[test]
fn issue_232_an_unnamed_tabs_agent_shows_the_terminals_title() {
    let silent = |address: &str| {
        let mut status = raw(address, Some("working"));
        if let Some(status) = &mut status.status {
            status.title = String::new();
        }
        status
    };
    let doc = readable(
        vec![space(A, "alpha", vec![unnamed("tb3", &["t3"])])],
        Some(A),
        &[],
    );
    let catalog = [session("default", Vec::new(), Some(doc))];
    let shown = |fact: Fact| {
        let facts = facts(&[("t3", fact)]);
        let (_, lines) = content(&catalog, &[silent("t3")], &facts);
        lines[0].shown.clone()
    };
    let titled = |title: &str| Fact {
        title: title.into(),
        ..Fact::default()
    };
    assert_eq!(shown(titled("Herdr session names")), "Herdr session names");
    assert_eq!(shown(titled("claude")), "claude");
    assert_eq!(shown(titled("~/src")), "claude");
    // A name given to the terminal says more than its program.
    let review = Fact {
        name: "review".into(),
        ..titled("claude")
    };
    assert_eq!(shown(review), "review");
}

/// A helper has no tab of its own; what it waits for shows on the space of
/// the agent that started it.
#[test]
fn a_helper_in_no_tab_marks_the_space_of_its_parent() {
    let doc = readable(
        vec![
            space(A, "alpha", vec![tab("tb1", &["t1"])]),
            space("sp2", "beta", vec![tab("tb2", &["t5"])]),
        ],
        Some(A),
        &[],
    );
    let catalog = [session("default", Vec::new(), Some(doc))];
    let started_by = |parent: &str| Fact {
        parent: Some(parent.into()),
        ..Fact::default()
    };
    let facts = facts(&[("t2", started_by("t1")), ("t3", started_by("t2"))]);
    let statuses = [
        raw("t1", Some("working")),
        raw("t2", None),
        raw("t3", Some("blocked")),
    ];
    let (spaces, lines) = content(&catalog, &statuses, &facts);
    let needs = spaces
        .iter()
        .map(|space| (space.name.as_str(), space.needs_you))
        .collect::<Vec<_>>();
    assert_eq!(needs, [("alpha", true), ("beta", false)]);
    let helper: Option<&AgentRow> = lines
        .iter()
        .map(|line| &line.row)
        .find(|row| row.identity.pane == "t3");
    assert_eq!(helper.map(|row| row.tab), Some(0), "it is in no tab");
}
