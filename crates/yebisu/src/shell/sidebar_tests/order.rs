use super::*;
use SidebarStatus::*;

#[test]
fn agents_order_needs_you_error_working_done_idle_unknown() {
    let mut rows = vec![
        row("h", "p1", "unknown", Unknown, 9),
        row("h", "p2", "idle", Idle, 8),
        row("h", "p3", "done", Done, 7),
        row("h", "p4", "working", Working, 6),
        row("h", "p5", "error", Error, 5),
        row("h", "p6", "needs", NeedsYou, 0),
    ];
    order_agents(&mut rows);
    assert_eq!(
        names(&rows),
        ["needs", "error", "working", "done", "idle", "unknown"]
    );
}

#[test]
fn same_status_newest_received_first() {
    let mut rows = vec![
        row("a", "p1", "older", Working, 3),
        row("a", "p2", "newest", Working, 7),
        row("a", "p3", "middle", Working, 5),
    ];
    order_agents(&mut rows);
    assert_eq!(names(&rows), ["newest", "middle", "older"]);
}

#[test]
fn cross_daemon_seq_is_ignored() {
    let state = SidebarState::default();
    let seen = |pane: &str, status, seq| Observed {
        pane: pane.into(),
        status,
        seq,
    };
    // First batches: host a reports a high daemon seq, host b a low one.
    state.observe("a", HerdrKind::Herdr1, "boot-a", &[seen("p", Idle, 100)]);
    state.observe("b", HerdrKind::Herdr1, "boot-b", &[seen("p", Idle, 1)]);
    // a changes first, b later; b's seq stays far below a's.
    state.observe("a", HerdrKind::Herdr1, "boot-a", &[seen("p", Working, 101)]);
    state.observe("b", HerdrKind::Herdr1, "boot-b", &[seen("p", Working, 2)]);
    let id = |host: &str| AgentIdentity {
        host: host.into(),
        kind: HerdrKind::Herdr1,
        pane: "p".into(),
    };
    let mut rows = vec![
        row("a", "p", "on-a", Working, state.received(&id("a"))),
        row("b", "p", "on-b", Working, state.received(&id("b"))),
    ];
    order_agents(&mut rows);
    // This iPad received b's change last, so b is on top despite seq 2 < 101.
    assert_eq!(names(&rows), ["on-b", "on-a"]);
    // The same daemon's seq still detects a change of the same agent.
    let before = state.received(&id("a"));
    state.observe("a", HerdrKind::Herdr1, "boot-a", &[seen("p", Working, 102)]);
    assert!(state.received(&id("a")) > before);
}

#[test]
fn initial_batch_orders_by_host_then_name() {
    let state = SidebarState::default();
    let batch = |names: &[&str]| {
        names
            .iter()
            .map(|n| Observed {
                pane: (*n).into(),
                status: Working,
                seq: 1,
            })
            .collect::<Vec<_>>()
    };
    state.observe("zeta", HerdrKind::Herdr1, "z", &batch(&["b", "a"]));
    state.observe("alpha", HerdrKind::Herdr1, "x", &batch(&["d", "c"]));
    let mut rows = Vec::new();
    for (host, panes) in [("zeta", ["b", "a"]), ("alpha", ["d", "c"])] {
        for pane in panes {
            let identity = AgentIdentity {
                host: host.into(),
                kind: HerdrKind::Herdr1,
                pane: pane.into(),
            };
            rows.push(row(host, pane, pane, Working, state.received(&identity)));
        }
    }
    assert!(
        rows.iter().all(|r| r.received == 0),
        "a first batch is stamped 0"
    );
    order_agents(&mut rows);
    assert_eq!(names(&rows), ["c", "d", "a", "b"]);
    // After a reconnect (new boot) the host's agents are a first batch again.
    state.observe(
        "zeta",
        HerdrKind::Herdr1,
        "z",
        &[Observed {
            pane: "a".into(),
            status: Done,
            seq: 2,
        }],
    );
    let a = AgentIdentity {
        host: "zeta".into(),
        kind: HerdrKind::Herdr1,
        pane: "a".into(),
    };
    assert!(state.received(&a) > 0);
    state.observe(
        "zeta",
        HerdrKind::Herdr1,
        "z2",
        &[Observed {
            pane: "a".into(),
            status: Done,
            seq: 1,
        }],
    );
    assert_eq!(state.received(&a), 0);
}

#[test]
fn agents_follow_saved_host_order() {
    use model::{AgentLine, HostEntry, HostLink, agents_list, order_hosts};
    let host = |name: &str, agent: &str| {
        let mut entry = HostEntry::new(name, HerdrKind::Herdr1, HostLink::Connected);
        entry.agents = vec![AgentLine {
            row: row(name, "p", agent, Working, 0),
            shown: agent.into(),
            space: None,
            space_id: None,
            tab_name: None,
            notes: Default::default(),
        }];
        entry
    };
    let mut hosts = vec![host("alpha", "a"), host("zeta", "z")];
    order_hosts(&mut hosts, &["zeta".into(), "alpha".into()]);
    let names = |lines: &[AgentLine]| lines.iter().map(|l| l.row.name.clone()).collect::<Vec<_>>();
    // A first batch follows the saved Hosts order, like the host rows.
    assert_eq!(names(&agents_list(&hosts)), ["z", "a"]);
    // Without a saved order, hosts (and their first batches) go by name.
    order_hosts(&mut hosts, &[]);
    assert_eq!(names(&agents_list(&hosts)), ["a", "z"]);
}

/// Going to a finished agent makes it Idle; its row stays under the finger
/// until the person goes to another one.
#[test]
fn issue_1508_an_opened_done_agent_keeps_its_place() {
    use model::{AgentLine, HostEntry, HostLink};
    let state = SidebarState::default();
    let id = |pane: &str| AgentIdentity {
        host: "h".into(),
        kind: HerdrKind::Herdr1,
        pane: pane.into(),
    };
    let list = |p1: (SidebarStatus, u64), p2: (SidebarStatus, u64)| {
        let agents = [("p1", p1.0, p1.1), ("p2", p2.0, p2.1), ("p3", Idle, 1)];
        let seen = agents.map(|(pane, status, seq)| Observed {
            pane: pane.into(),
            status,
            seq,
        });
        state.observe("h", HerdrKind::Herdr1, "b", &seen);
        let mut host = HostEntry::new("h", HerdrKind::Herdr1, HostLink::Connected);
        host.agents = agents
            .iter()
            .map(|(pane, status, _)| AgentLine {
                row: row("h", pane, pane, *status, state.received(&id(pane))),
                shown: (*pane).into(),
                space: None,
                space_id: None,
                tab_name: None,
                notes: Default::default(),
            })
            .collect();
        state
            .ordered_agents(&[host])
            .iter()
            .map(|line| (line.shown.clone(), line.row.status))
            .collect::<Vec<_>>()
    };
    let rows = |rows: [(&str, SidebarStatus); 3]| rows.map(|(pane, status)| (pane.into(), status));
    assert_eq!(
        list((Done, 1), (Done, 1)),
        rows([("p1", Done), ("p2", Done), ("p3", Idle)])
    );
    state.note_opened(id("p1"));
    for seq in [2, 3] {
        assert_eq!(
            list((Idle, seq), (Done, 1)),
            rows([("p1", Idle), ("p2", Done), ("p3", Idle)])
        );
    }
    // Work is news wherever the person is, and what follows it is too.
    assert_eq!(
        list((Working, 4), (Done, 1)),
        rows([("p1", Working), ("p2", Done), ("p3", Idle)])
    );
    assert_eq!(
        list((Idle, 5), (Done, 1)),
        rows([("p2", Done), ("p1", Idle), ("p3", Idle)])
    );
    // Another agent is opened: p1 is one of the Idle ones.
    list((Done, 6), (Done, 1));
    assert_eq!(list((Idle, 7), (Done, 1))[0].0, "p1");
    state.note_opened(id("p2"));
    assert_eq!(list((Idle, 7), (Done, 1))[0].0, "p2");
    // Seen elsewhere before it is opened here: it does not come back up.
    state.note_opened(id("p1"));
    assert_eq!(list((Idle, 7), (Done, 1))[0].0, "p2");
}

/// The opened row stays where it was among the Done ones, also over a
/// reconnect; the pane of another daemon run is another agent.
#[test]
fn an_opened_row_keeps_its_place_on_the_same_daemon_only() {
    use model::{AgentLine, HostEntry, HostLink};
    let state = SidebarState::default();
    let id = |pane: &str| AgentIdentity {
        host: "h".into(),
        kind: HerdrKind::Herdr1,
        pane: pane.into(),
    };
    let list = |boot: &str, agents: [(&str, SidebarStatus, u64); 3]| {
        let seen = agents.map(|(pane, status, seq)| Observed {
            pane: pane.into(),
            status,
            seq,
        });
        state.observe("h", HerdrKind::Herdr1, boot, &seen);
        let mut host = HostEntry::new("h", HerdrKind::Herdr1, HostLink::Connected);
        host.agents = agents
            .iter()
            .map(|(pane, status, _)| AgentLine {
                row: row("h", pane, pane, *status, state.received(&id(pane))),
                shown: (*pane).into(),
                space: None,
                space_id: None,
                tab_name: None,
                notes: Default::default(),
            })
            .collect();
        let lines = state.ordered_agents(&[host]);
        lines.into_iter().map(|line| line.shown).collect::<Vec<_>>()
    };
    let one = [("p1", Done, 1), ("p2", Done, 1), ("p3", Done, 1)];
    assert_eq!(list("b", one), ["p1", "p2", "p3"]);
    state.note_opened(id("p2"));
    let two = [("p1", Done, 1), ("p2", Idle, 2), ("p3", Done, 1)];
    assert_eq!(list("b", two), ["p1", "p2", "p3"], "it does not move up");
    state.forget("h", HerdrKind::Herdr1);
    assert_eq!(
        list("b", two),
        ["p1", "p2", "p3"],
        "the same daemon is back"
    );
    state.forget("h", HerdrKind::Herdr1);
    assert_eq!(list("c", two), ["p1", "p3", "p2"], "another daemon run");
}
