//! Issue 1064: output of a host that is not on screen draws no frame, while
//! everything the lists show of that host still does.
use super::*;
use gpui::{Entity, TestAppContext, VisualTestContext};

/// Runs the application's own poll for `steps` periods.
fn polls(cx: &mut VisualTestContext, steps: usize) {
    for _ in 0..steps {
        cx.executor().advance_clock(Duration::from_millis(33));
        cx.run_until_parked();
    }
}

fn frames(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> u64 {
    view.read_with(cx, |this, _| this.find_handoff.frames)
}

/// Polls until no answer of a peer has drawn a frame for a while.
fn settle(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut quiet = 0;
    while quiet < 30 {
        assert!(
            Instant::now() < deadline,
            "the window keeps redrawing without news"
        );
        let before = frames(view, cx);
        polls(cx, 1);
        std::thread::sleep(Duration::from_millis(5));
        quiet = if frames(view, cx) == before {
            quiet + 1
        } else {
            0
        };
    }
}

fn connect(view: &Entity<Smoke>, cx: &mut VisualTestContext, host: &str) -> impl Sized + use<> {
    let (client, receipts) =
        crate::mock_peer::connect_quiet().unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, _| {
        this.select_host(host);
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
        this.terminal.open = true;
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    while !view.update(cx, |this, cx| {
        this.poll_terminal(cx);
        this.terminal.live.surface.is_some()
    }) {
        assert!(Instant::now() < deadline, "{host} has no surface");
        std::thread::sleep(Duration::from_millis(5));
    }
    receipts
}

/// Gives the reader's mailbox of `terminal` the next frame of its output.
fn print(terminal: &TerminalView) -> u64 {
    let mut live = terminal
        .link
        .inbox
        .lock()
        .unwrap_or_else(|e| panic!("inbox: {e}"));
    let mut surface = live
        .surface
        .as_deref()
        .cloned()
        .unwrap_or_else(|| panic!("surface"));
    surface.surface_revision += 1;
    let turn = usize::try_from(surface.surface_revision).unwrap_or_default();
    if let Some(spinner) = surface.frame.cells.first_mut() {
        spinner.symbol = ["|", "/", "-", "\\"][turn % 4].into();
    }
    let revision = surface.surface_revision;
    live.apply(ClientEvent::Surface(Arc::new(surface)));
    revision
}

fn shown_revision(terminal: &TerminalView) -> Option<u64> {
    let surface = terminal.live.surface.as_ref();
    surface.map(|surface| surface.surface_revision)
}

#[gpui::test]
fn issue_1064_output_of_a_hidden_host_draws_no_frame(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(gpui::size(gpui::px(1200.), gpui::px(1000.)));
    let _a = connect(&view, cx, "A");
    let _b = connect(&view, cx, "B");
    settle(&view, cx);
    let idle = frames(&view, cx);
    polls(cx, 91);
    assert_eq!(frames(&view, cx), idle, "3 s without news");

    // The first update after the switch may draw once: it says what the
    // lists show of A from now on.
    view.read_with(cx, |this, _| print(&this.board.hidden["A"]));
    settle(&view, cx);
    let quiet = frames(&view, cx);
    for _ in 0..30 {
        let revision = view.read_with(cx, |this, _| print(&this.board.hidden["A"]));
        polls(cx, 1);
        view.read_with(cx, |this, _| {
            let live = shown_revision(&this.board.hidden["A"]);
            assert_eq!(live, Some(revision), "the output is still kept");
        });
    }
    assert_eq!(frames(&view, cx), quiet, "one second of hidden output");

    // Its agent's status is in the lists, output in the same poll or not.
    view.read_with(cx, |this, _| {
        let hidden = &this.board.hidden["A"];
        print(hidden);
        let mut live = hidden
            .link
            .inbox
            .lock()
            .unwrap_or_else(|e| panic!("inbox: {e}"));
        let mut newer = live
            .snapshot
            .as_deref()
            .cloned()
            .unwrap_or_else(|| panic!("snapshot"));
        newer.agents[0].agent_status = AgentStatus::Done;
        newer.revision += 1;
        live.apply(ClientEvent::Snapshot(Arc::new(newer)));
    });
    polls(cx, 1);
    let drawn = frames(&view, cx);
    assert!(drawn > quiet, "a hidden agent's new status is drawn");

    // So is the end of its connection.
    view.read_with(cx, |this, _| {
        this.board.hidden["A"]
            .link
            .inbox
            .lock()
            .unwrap_or_else(|e| panic!("inbox: {e}"))
            .apply(ClientEvent::Disconnected {
                reason: "gone".into(),
                ssh: None,
            });
    });
    polls(cx, 1);
    assert!(frames(&view, cx) > drawn, "a lost hidden host is drawn");

    // The selected host's own output is drawn as before.
    let before = frames(&view, cx);
    view.read_with(cx, |this, _| print(&this.terminal));
    polls(cx, 1);
    assert!(frames(&view, cx) > before, "the shown terminal's output");

    // With the Hosts list over it, the selected terminal is not drawn either.
    view.update(cx, |this, cx| {
        this.terminal.open = false;
        cx.notify();
    });
    view.read_with(cx, |this, _| print(&this.terminal));
    settle(&view, cx);
    let listed = frames(&view, cx);
    view.read_with(cx, |this, _| print(&this.terminal));
    polls(cx, 2);
    assert_eq!(frames(&view, cx), listed, "output under the Hosts list");
}

/// Host A runs Herdr 2 on `peer` and is off the screen; B is on it. Returns
/// the address of A's terminal.
fn hidden_herdr2<'a>(
    cx: &'a mut TestAppContext,
    peer: &crate::core_mock::Host,
) -> (
    Entity<Smoke>,
    String,
    impl Sized + use<>,
    &'a mut VisualTestContext,
) {
    let (backend, _wire) = peer.recorded(false).unwrap_or_else(|e| panic!("peer: {e}"));
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(gpui::size(gpui::px(1200.), gpui::px(1000.)));
    view.update(cx, |this, cx| {
        this.select_host("A");
        this.connect_core_using(cx, move |_| Ok(backend));
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    while !view.update(cx, |this, cx| {
        this.poll_terminal(cx);
        this.terminal.live.connected && this.terminal.live.surface.is_some()
    }) {
        assert!(Instant::now() < deadline, "the core has no surface");
        std::thread::sleep(Duration::from_millis(5));
    }
    let address = view.read_with(cx, |this, _| {
        let terminal = &this.terminal;
        let core = terminal.core.as_ref().unwrap_or_else(|| panic!("core"));
        core.sessions(terminal.live.input_epoch)[0].tabs[0].panes[0].clone()
    });
    let b = connect(&view, cx, "B");
    settle(&view, cx);
    (view, address, b, cx)
}

/// Herdr 2 publishes a new snapshot with every output, and its lists come
/// from mailboxes beside it.
#[gpui::test]
fn issue_1064_output_of_a_hidden_herdr_2_host_draws_no_frame(cx: &mut TestAppContext) {
    let peer = crate::core_mock::Host::default();
    let (view, address, _b, cx) = hidden_herdr2(cx, &peer);
    let revision = |cx: &mut VisualTestContext| {
        view.read_with(cx, |this, _| {
            let live = &this.board.hidden_core["A"].live;
            live.surface.as_ref().map(|s| s.projection_revision)
        })
    };
    // Real output from here on: the worker composes and publishes it.
    let print = |cx: &mut VisualTestContext| {
        let before = revision(cx);
        peer.history().deliver_fixture(&address, b"x");
        let deadline = Instant::now() + Duration::from_secs(10);
        while revision(cx) == before {
            assert!(Instant::now() < deadline, "the output never arrived");
            polls(cx, 1);
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    print(cx);
    settle(&view, cx);
    let quiet = frames(&view, cx);
    for _ in 0..10 {
        print(cx);
    }
    assert_eq!(frames(&view, cx), quiet, "hidden Herdr 2 output");

    // A status the poll lists marks the same mailbox as the output does.
    view.read_with(cx, |this, _| {
        let hidden = &this.board.hidden_core["A"];
        let core = hidden.core.as_ref().unwrap_or_else(|| panic!("core"));
        let status = serde_json::from_value(serde_json::json!({
            "app": "claude", "state": "blocked", "title": "asks"
        }))
        .unwrap_or_else(|e| panic!("status: {e}"));
        core.statuses_mailbox()
            .publish(vec![crate::shell::herdr2_frame::CoreStatus {
                address: address.clone(),
                status: Some(status),
            }]);
        hidden
            .link
            .inbox
            .lock()
            .unwrap_or_else(|e| panic!("inbox: {e}"))
            .dirty = true;
    });
    polls(cx, 2);
    assert!(frames(&view, cx) > quiet, "a hidden agent now asks");

    // A terminal that turns into a viewer of an agent, or a process that
    // tells two rows are one agent, takes a row from the list while every
    // status stays the same.
    for what in ["views", "pids"] {
        settle(&view, cx);
        let before = frames(&view, cx);
        view.read_with(cx, |this, _| {
            let core = this.board.hidden_core["A"].core.as_ref();
            let mailbox = core.unwrap_or_else(|| panic!("core")).statuses_mailbox();
            if what == "views" {
                mailbox.publish_views(&[("viewer", &address)]);
            } else {
                mailbox.publish_pids(&[(&address, 7)]);
            }
        });
        print(cx);
        polls(cx, 1);
        assert!(frames(&view, cx) > before, "the agents' {what} changed");
    }
    view.update(cx, |this, _| this.board.hidden_core.clear());
}

/// One list of A's core arrived: `agent` is its terminal's status, and `facts`
/// what the list says of the terminals beside it. The worker marks the mailbox.
fn listed(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    agent: (&str, &str),
    facts: crate::core::kin::Facts,
) {
    view.read_with(cx, |this, _| {
        let hidden = &this.board.hidden_core["A"];
        let core = hidden.core.as_ref().unwrap_or_else(|| panic!("core"));
        let (address, state) = agent;
        let status = serde_json::json!({"app": "claude", "state": state, "title": "Fix login"});
        let mailbox = core.statuses_mailbox();
        mailbox.publish_facts(facts);
        mailbox.publish(vec![crate::shell::herdr2_frame::CoreStatus {
            address: address.to_owned(),
            status: serde_json::from_value(status).unwrap_or_else(|e| panic!("status: {e}")),
        }]);
        let mut live = hidden.link.inbox.lock();
        live.as_mut().unwrap_or_else(|e| panic!("inbox: {e}")).dirty = true;
    });
}

/// The Inbox lists every host: an agent of a hidden one that finished is
/// there at the app's next poll, without a tap.
#[gpui::test]
fn a_hidden_hosts_finished_agent_reaches_the_inbox_without_a_tap(cx: &mut TestAppContext) {
    let peer = crate::core_mock::Host::default();
    let (view, address, _b, cx) = hidden_herdr2(cx, &peer);
    view.update(cx, |this, cx| {
        this.show_sidebar_view(crate::settings::sidebar_view::SidebarView::Inbox, cx);
    });
    listed(&view, cx, (&address, "working"), Default::default());
    settle(&view, cx);
    let drawn = |cx: &mut VisualTestContext, group| cx.debug_bounds(group).is_some();
    assert!(drawn(cx, "inbox-group-working"), "the agent works");
    assert!(!drawn(cx, "inbox-group-done"));
    let before = frames(&view, cx);
    listed(&view, cx, (&address, "done"), Default::default());
    polls(cx, 2);
    assert!(frames(&view, cx) > before, "the Inbox is not drawn again");
    assert!(drawn(cx, "inbox-group-done"), "the agent is done");
    assert!(!drawn(cx, "inbox-group-working"));
    view.update(cx, |this, _| this.board.hidden_core.clear());
}

/// A hidden host's list can say something new of a terminal while every
/// status stays the same: who started it, and what it is called.
#[gpui::test]
fn what_a_list_says_of_a_hidden_hosts_terminals_is_drawn(cx: &mut TestAppContext) {
    use crate::core::kin::{Fact, Facts};
    let peer = crate::core_mock::Host::default();
    let (view, address, _b, cx) = hidden_herdr2(cx, &peer);
    listed(&view, cx, (&address, "working"), Facts::new());
    settle(&view, cx);
    for fact in [
        Fact {
            name: "deploys".into(),
            ..Fact::default()
        },
        Fact {
            name: "deploys".into(),
            parent: Some("t9".into()),
            ..Fact::default()
        },
    ] {
        let before = frames(&view, cx);
        let facts = Facts::from([(address.clone(), fact.clone())]);
        listed(&view, cx, (&address, "working"), facts);
        polls(cx, 1);
        assert!(frames(&view, cx) > before, "{fact:?} is not drawn");
        settle(&view, cx);
    }
    view.update(cx, |this, _| this.board.hidden_core.clear());
}

/// More polls than the Inbox waits before it reads every host again.
const READ: usize = 40;

/// Whether AGENTS draws the agent at `pane` of host A as pinned.
fn marked(view: &Entity<Smoke>, cx: &mut VisualTestContext, pane: &str) -> bool {
    view.read_with(cx, |this, _| {
        let id = crate::shell::sidebar::AgentIdentity {
            host: "A".into(),
            kind: HerdrKind::Herdr2,
            pane: pane.to_owned(),
        };
        this.shell.sidebar.pin_index(&id, "").is_some()
    })
}

/// Another Herdr client pins an agent of a hidden host, and nothing else
/// changes: AGENTS and the Inbox draw the mark. No status changed, so nothing
/// wakes the host's view, and the Inbox finds it at its own next read.
#[gpui::test]
fn a_pin_of_a_hidden_hosts_agent_is_drawn(cx: &mut TestAppContext) {
    let peer = crate::core_mock::Host::default();
    let (view, address, _b, cx) = hidden_herdr2(cx, &peer);
    let list = |cx: &mut VisualTestContext, labels: serde_json::Value| {
        let terminal = serde_json::json!({
            "address": address, "state": "live", "labels": labels,
            "status": {"app": "claude", "state": "working", "title": "Fix login"},
        });
        let terminal = serde_json::from_value(terminal).unwrap_or_else(|e| panic!("{e}"));
        view.read_with(cx, |this, _| {
            let hidden = &this.board.hidden_core["A"];
            let core = hidden.core.as_ref().unwrap_or_else(|| panic!("core"));
            let mailbox = core.statuses_mailbox();
            let statuses = mailbox.note(Instant::now(), &[terminal], ("", ""));
            mailbox.publish(statuses);
        });
    };
    list(cx, serde_json::json!({}));
    polls(cx, READ);
    settle(&view, cx);
    assert!(!marked(&view, cx, &address));
    for (labels, pinned) in [
        (serde_json::json!({"herdr.pinned": "1"}), true),
        (serde_json::json!({}), false),
    ] {
        let before = frames(&view, cx);
        list(cx, labels.clone());
        polls(cx, READ);
        assert_eq!(marked(&view, cx, &address), pinned);
        assert!(frames(&view, cx) > before, "pinned: {pinned} is not drawn");
        settle(&view, cx);
        let quiet = frames(&view, cx);
        list(cx, labels);
        polls(cx, READ);
        assert_eq!(frames(&view, cx), quiet, "the same list again");
    }
    view.update(cx, |this, _| this.board.hidden_core.clear());
}

/// The same for a session of the hidden host that its terminal does not
/// show: only the discovery lists it.
#[gpui::test]
fn a_pin_in_another_session_of_a_hidden_host_is_drawn(cx: &mut TestAppContext) {
    let peer = crate::core_mock::Host::default();
    let (view, _address, _b, cx) = hidden_herdr2(cx, &peer);
    let list = |cx: &mut VisualTestContext, labels: serde_json::Value| {
        let status = serde_json::json!({"app": "claude", "state": "working", "title": "far"});
        let line = serde_json::json!(["space-7", ["core-7", [
            {"address": "t9", "state": "live", "status": status, "labels": labels},
        ], 70]]);
        view.read_with(cx, |this, _| {
            let hidden = &this.board.hidden_core["A"];
            let core = hidden.core.as_ref().unwrap_or_else(|| panic!("core"));
            core.publish_discovery(None, "A", format!("{line}\n").as_bytes())
                .unwrap_or_else(|e| panic!("{e}"));
        });
    };
    list(cx, serde_json::json!({}));
    polls(cx, READ);
    settle(&view, cx);
    let before = frames(&view, cx);
    list(cx, serde_json::json!({"herdr.pinned": "1"}));
    polls(cx, READ);
    assert!(marked(&view, cx, "space-7\0t9"));
    assert!(frames(&view, cx) > before, "the pin is not drawn");
    view.update(cx, |this, _| this.board.hidden_core.clear());
}

/// The small maps in the sidebar and the list of spaces show a hidden host's
/// tabs too: another client splits one of them, and its map is drawn.
#[gpui::test]
fn a_split_on_a_hidden_host_draws_its_map(cx: &mut TestAppContext) {
    let peer = crate::core_mock::Host::default();
    let (view, _address, _b, cx) = hidden_herdr2(cx, &peer);
    let before = frames(&view, cx);
    view.read_with(cx, |this, _| {
        let hidden = &this.board.hidden_core["A"];
        let core = hidden.core.as_ref().unwrap_or_else(|| panic!("core"));
        let epoch = hidden.live.input_epoch;
        let mut rows = core.sessions(epoch);
        rows[0].tabs[0].panes.push("t77".into());
        core.publish_sessions(epoch, rows);
        let mut live = hidden.link.inbox.lock();
        live.as_mut().unwrap_or_else(|e| panic!("inbox: {e}")).dirty = true;
    });
    polls(cx, 1);
    assert!(frames(&view, cx) > before, "the map is not drawn");
    view.update(cx, |this, _| this.board.hidden_core.clear());
}

/// The first agent of `terminal` is `status` from now on.
fn report(terminal: &TerminalView, status: AgentStatus) {
    let mut live = terminal
        .link
        .inbox
        .lock()
        .unwrap_or_else(|e| panic!("inbox: {e}"));
    let latest = live.pending_snapshot.as_ref().or(live.snapshot.as_ref());
    let mut newer = latest
        .map(|snapshot| (**snapshot).clone())
        .unwrap_or_else(|| panic!("snapshot"));
    newer.agents[0].agent_status = status;
    newer.revision += 1;
    live.apply(ClientEvent::Snapshot(Arc::new(newer)));
}

#[gpui::test]
fn issue_604_a_hidden_spinner_draws_nothing_and_a_blocked_agent_one_frame(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(gpui::size(gpui::px(1200.), gpui::px(1000.)));
    let _a = connect(&view, cx, "A");
    let _b = connect(&view, cx, "B");
    settle(&view, cx);
    view.read_with(cx, |this, _| {
        print(&this.board.hidden["A"]);
    });
    settle(&view, cx);
    let quiet = frames(&view, cx);
    let mut last = 0;
    for _ in 0..100 {
        last = view.read_with(cx, |this, _| print(&this.board.hidden["A"]));
        view.update(cx, |this, cx| this.poll_terminal(cx));
        cx.run_until_parked();
    }
    view.read_with(cx, |this, _| {
        assert_eq!(shown_revision(&this.board.hidden["A"]), Some(last));
    });
    assert_eq!(frames(&view, cx), quiet, "100 turns of a hidden spinner");
    for (drawn, status) in [(1, AgentStatus::Working), (2, AgentStatus::Blocked)] {
        view.read_with(cx, |this, _| {
            report(&this.board.hidden["A"], status);
        });
        polls(cx, 5);
        assert_eq!(frames(&view, cx), quiet + drawn, "{status:?} is drawn once");
    }
}

#[gpui::test]
fn issue_273_many_busy_hidden_hosts_leave_an_idle_window_at_rest(cx: &mut TestAppContext) {
    const HIDDEN: [&str; 4] = ["A", "C", "D", "E"];
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(gpui::size(gpui::px(1200.), gpui::px(1000.)));
    let _hidden = HIDDEN.map(|host| connect(&view, cx, host));
    let _b = connect(&view, cx, "B");
    settle(&view, cx);
    let push = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        for host in HIDDEN {
            view.read_with(cx, |this, _| print(&this.board.hidden[host]));
        }
        polls(cx, 1);
    };
    push(&view, cx);
    settle(&view, cx);
    let quiet = frames(&view, cx);
    for _ in 0..45 {
        push(&view, cx);
    }
    assert_eq!(frames(&view, cx), quiet, "180 updates of hidden hosts");
    view.read_with(cx, |this, _| {
        report(&this.board.hidden["D"], AgentStatus::Done);
    });
    push(&view, cx);
    assert!(frames(&view, cx) > quiet, "an agent finished");
}

/// The other half of issue 604: a program on screen that writes the same
/// cells over and over (a full-screen program's idle repaint) changes
/// nothing, and the Herdr 2 worker publishes nothing for it.
#[gpui::test]
fn issue_604_a_shown_program_that_repaints_the_same_cells_draws_no_frame(cx: &mut TestAppContext) {
    let peer = crate::core_mock::Host::default();
    let (backend, _wire) = peer.recorded(false).unwrap_or_else(|e| panic!("peer: {e}"));
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(gpui::size(gpui::px(1200.), gpui::px(1000.)));
    view.update(cx, |this, cx| {
        this.select_host("issue-604");
        this.connect_core_using(cx, move |_| Ok(backend));
    });
    let shows = |view: &Entity<Smoke>, cx: &mut VisualTestContext, text: &str| {
        view.read_with(cx, |this, _| {
            let surface = this.terminal.live.surface.as_ref();
            surface.is_some_and(|surface| {
                let cells = surface.frame.cells.iter();
                let cells = cells.map(|cell| cell.symbol.as_str());
                cells.collect::<String>().contains(text)
            })
        })
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    while !view.read_with(cx, |this, _| this.terminal.live.surface.is_some()) {
        assert!(Instant::now() < deadline, "the core has no surface");
        polls(cx, 1);
        std::thread::sleep(Duration::from_millis(5));
    }
    let address = view.read_with(cx, |this, _| {
        let terminal = &this.terminal;
        let core = terminal.core.as_ref().unwrap_or_else(|| panic!("core"));
        core.sessions(terminal.live.input_epoch)[0].tabs[0].panes[0].clone()
    });
    let print = |view: &Entity<Smoke>, cx: &mut VisualTestContext, bytes: &str, text: &str| {
        peer.history().deliver_fixture(&address, bytes.as_bytes());
        let deadline = Instant::now() + Duration::from_secs(10);
        while !shows(view, cx, text) {
            assert!(Instant::now() < deadline, "{text} never arrived");
            polls(cx, 1);
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    settle(&view, cx);
    let repaint = "\x1b[5;1Hidle 0%\x1b[6;1H";
    print(&view, cx, repaint, "idle 0%");
    settle(&view, cx);
    let revision = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        view.read_with(cx, |this, _| shown_revision(&this.terminal))
    };
    let (quiet, before) = (frames(&view, cx), revision(&view, cx));
    for _ in 0..20 {
        peer.history().deliver_fixture(&address, repaint.as_bytes());
        std::thread::sleep(Duration::from_millis(15));
        polls(cx, 1);
    }
    assert_eq!(frames(&view, cx), quiet, "20 repaints of the same cells");
    // One more, of other cells: it is the very next state published.
    print(&view, cx, "\x1b[5;1Hidle 9%\x1b[6;1H", "idle 9%");
    assert_eq!(
        revision(&view, cx),
        before.map(|revision| revision + 1),
        "the repaints were published"
    );
}
