//! One AGENTS row per agent when a terminal only shows another (SH1-622).
//! On work-pro, `t1r3` ran `hc attach sh1-cloud/t3r` in a `bonsai` tab, and
//! herdr-core copied the agent's status and title into it, so the agent had
//! two rows. The fixtures copy that list of 2026-12-09.
use super::{
    doc_rows::{A, readable, session, space, tab},
    *,
};
use crate::{
    core::{Session, SessionInfo},
    hosts::HostName,
    live::Live,
    shell::{
        herdr2_frame::sidebar::{Views, drop_viewers, herdr2_hosts},
        sidebar::model::HostEntry,
        single_pane::Mailbox,
    },
};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

const TITLE: &str = "Work-pro移行対象のリスト作成";

/// A status as herdr-core gives it to an agent and, copied, to its viewer:
/// distinct agents share the app and often the title too.
fn copied(address: &str, state: &str) -> CoreStatus {
    let mut status = raw(address, Some(state));
    if let Some(status) = &mut status.status {
        status.app = "claude-code".into();
        status.title = TITLE.into();
    }
    status
}

/// A connected host that shows `default`, with the rows of `catalog`.
fn entry(host: &str, catalog: &[SessionInfo], statuses: &[CoreStatus]) -> HostEntry {
    rows::host_entry(
        HostEntry::new(host, HerdrKind::Herdr2, HostLink::Connected),
        "default",
        (catalog, &[]),
        statuses,
        &SidebarState::default(),
    )
}

/// `host` shows `default`, where each viewer shows its terminal.
fn shows(host: &str, pairs: &[(&str, &str)]) -> Views {
    let pairs = pairs
        .iter()
        .map(|(viewer, shown)| ((*viewer).to_owned(), (*shown).to_owned()))
        .collect();
    Views::from([(host.to_owned(), ("default".to_owned(), pairs))])
}

/// Each row's pane and place, sorted.
fn rows_of(host: &HostEntry) -> Vec<(String, String)> {
    let name = HostName::new(&host.host);
    let mut rows = host
        .agents
        .iter()
        .map(|line| (line.row.identity.pane.clone(), line.place(&name)))
        .collect::<Vec<_>>();
    rows.sort();
    rows
}

fn row(pane: &str, place: &str) -> (String, String) {
    (pane.to_owned(), place.to_owned())
}

/// T1: the viewer sits in a tab, so its row stays, where the owner already
/// watches the agent; the name no longer needs a suffix.
#[test]
fn a_viewer_and_the_agent_it_shows_have_one_row() {
    let doc = readable(
        vec![space(A, "bonsai", vec![tab("tb1", &["t1r3"])])],
        None,
        &[],
    );
    let catalog = [session("default", Vec::new(), Some(doc))];
    let statuses = [copied("t1r3", "done"), copied("sh1-cloud/t3r", "done")];
    let mut hosts = [entry("work-pro", &catalog, &statuses)];
    assert_eq!(hosts[0].agents.len(), 2);
    drop_viewers(&mut hosts, &shows("work-pro", &[("t1r3", "sh1-cloud/t3r")]));
    assert_eq!(rows_of(&hosts[0]), [row("t1r3", "bonsai · work-pro")]);
    assert_eq!(hosts[0].agents[0].shown, TITLE);
}

/// T1, as the sidebar builds it: the views come from the session's own list.
#[test]
fn the_sidebar_shows_a_viewed_agent_once() {
    let core = Session::start(
        "work-pro".into(),
        1,
        Arc::new(Mutex::new(Live::default())),
        || Err(crate::Error::Ssh("fixture: never connects".into())),
        None,
        Mailbox::detached(),
    )
    .unwrap_or_else(|e| panic!("session: {e}"));
    core.statuses_mailbox()
        .publish_views(&[("t1r3", "sh1-cloud/t3r")]);
    core.statuses_mailbox().publish(vec![
        copied("t1r3", "done"),
        copied("sh1-cloud/t3r", "done"),
    ]);
    let mut shown = TerminalView {
        core_mode: true,
        core: Some(core),
        ..TerminalView::default()
    };
    shown.reconnect.target = "work-pro".into();
    shown.live.connected = true;
    let hosts = herdr2_hosts(&SidebarState::default(), &shown, &BTreeMap::new());
    assert_eq!(hosts.len(), 1);
    assert_eq!(rows_of(&hosts[0]), [row("t1r3", "default · work-pro")]);
}

/// T2: agents of a machine not saved here keep one row each, placed by
/// their machine, though their app, status and title are all the same.
#[test]
fn distinct_agents_of_an_unsaved_machine_keep_their_rows() {
    let catalog = [session("default", Vec::new(), None)];
    let statuses =
        ["sh1-cloud/t1c", "sh1-cloud/t4y", "sh1-cloud/t4z"].map(|a| copied(a, "working"));
    let mut hosts = [entry("work-pro", &catalog, &statuses)];
    drop_viewers(&mut hosts, &shows("work-pro", &[("t1r3", "sh1-cloud/t3r")]));
    assert_eq!(
        rows_of(&hosts[0]),
        [
            row("sh1-cloud/t1c", "sh1-cloud · work-pro"),
            row("sh1-cloud/t4y", "sh1-cloud · work-pro"),
            row("sh1-cloud/t4z", "sh1-cloud · work-pro"),
        ]
    );
}

/// T3: the agent finished between two lists, or the views are one poll
/// older than the statuses: the viewer keeps its row.
#[test]
fn a_viewer_whose_agent_left_the_list_keeps_its_row() {
    let catalog = [session("default", vec![tab("a", &["t1r3"])], None)];
    let mut hosts = [entry("work-pro", &catalog, &[copied("t1r3", "done")])];
    drop_viewers(&mut hosts, &shows("work-pro", &[("t1r3", "sh1-cloud/t3r")]));
    assert_eq!(rows_of(&hosts[0]), [row("t1r3", "default · work-pro")]);
}

/// T4: a view of a terminal that is not an agent drops nothing.
#[test]
fn a_view_of_a_plain_terminal_drops_nothing() {
    let catalog = [session("default", Vec::new(), None)];
    let statuses = [copied("t1r3", "done"), raw("t7", None)];
    let mut hosts = [entry("work-pro", &catalog, &statuses)];
    drop_viewers(&mut hosts, &shows("work-pro", &[("t1r3", "t7")]));
    assert_eq!(rows_of(&hosts[0]), [row("t1r3", "work-pro")]);
}

/// T5: when both rows have a tab, or neither has, the agent's own row stays;
/// when only the agent's has one, that one.
#[test]
fn when_both_are_in_tabs_the_agents_own_row_stays() {
    let statuses = [copied("t3", "blocked"), copied("t5", "blocked")];
    let both = [session(
        "default",
        vec![tab("a", &["t3"]), tab("b", &["t5"])],
        None,
    )];
    let neither = [session("default", Vec::new(), None)];
    let agent_only = [session("default", vec![tab("a", &["t3"])], None)];
    for (catalog, place) in [
        (&both, "default · work-pro"),
        (&neither, "work-pro"),
        (&agent_only, "default · work-pro"),
    ] {
        let mut hosts = [entry("work-pro", catalog, &statuses)];
        drop_viewers(&mut hosts, &shows("work-pro", &[("t5", "t3")]));
        assert_eq!(rows_of(&hosts[0]), [row("t3", place)], "{catalog:?}");
    }
}

/// T9: one host's viewer never drops a row of another host, whose terminals
/// may have the same addresses.
#[test]
fn a_hosts_views_never_drop_another_hosts_rows() {
    let catalog = [session("default", vec![tab("a", &["t1r3"])], None)];
    let statuses = [copied("t1r3", "done"), copied("t3r", "done")];
    let mut hosts = [
        entry("work-pro", &catalog, &statuses),
        entry("pro-dev", &catalog, &statuses),
    ];
    drop_viewers(&mut hosts, &shows("work-pro", &[("t1r3", "t3r")]));
    assert_eq!(rows_of(&hosts[0]), [row("t1r3", "default · work-pro")]);
    assert_eq!(
        rows_of(&hosts[1]),
        [row("t1r3", "default · pro-dev"), row("t3r", "pro-dev")]
    );
}

/// The views are of the session the host shows; another session's core has
/// terminals of its own with the same addresses.
#[test]
fn a_viewer_of_the_shown_session_drops_no_row_of_another() {
    let mut other = session("space-1", Vec::new(), None);
    other.statuses = vec![copied("t1r3", "working"), copied("t3r", "working")];
    let catalog = [session("default", vec![tab("a", &["t1r3"])], None), other];
    let statuses = [copied("t1r3", "done"), copied("t3r", "done")];
    let mut hosts = [entry("work-pro", &catalog, &statuses)];
    drop_viewers(&mut hosts, &shows("work-pro", &[("t1r3", "t3r")]));
    assert_eq!(
        rows_of(&hosts[0]),
        [
            row("space-1\0t1r3", "work-pro"),
            row("space-1\0t3r", "work-pro"),
            row("t1r3", "default · work-pro"),
        ]
    );
}
