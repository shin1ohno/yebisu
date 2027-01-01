//! Receipts, faults, arrangements and agents of the Herdr 1 host, through the
//! production client and, where the order of the bytes counts, on the wire.
use super::{
    super::super::tests::{Rig, Viewer, commit, hosts_record, press, rows},
    *,
};
use crate::board::snapshot;
use sheprd_client::{ClientEvent, Method, protocol::ClientKeyCode};
use std::{io::Write as _, time::Duration};
use yebisu_check::event::{By, Event};

fn panes(viewer: &Viewer) -> Vec<String> {
    let panes = viewer.panes().into_iter();
    panes.map(|pane| pane.pane_id).collect()
}

fn focused(live: &crate::live::Live) -> Option<&str> {
    snapshot(live)?.focused_pane_id.as_deref()
}

/// The arguments of the last request by this name.
fn args(events: &[Event], called: &str) -> Value {
    let found = events.iter().rev().find_map(|event| match event {
        Event::Request { method, args, .. } if method == called => Some(args.clone()),
        _ => None,
    });
    Value::Object(found.unwrap_or_else(|| panic!("no {called}")))
}

#[test]
fn a_receipt_names_arguments_sizes_and_the_connection() {
    let rig = Rig::start();
    let mut app = Viewer::dial("h1");
    for (direction, label) in [("right", "one"), ("down", "two")] {
        let split = json!({"target_pane_id": "p1", "direction": direction});
        app.request(Method::PaneSplit, split);
        assert_eq!(
            args(&rig.events(), "pane.split"),
            json!({"direction": direction})
        );
        app.request(Method::TabRename, json!({"tab_id": "t1", "label": label}));
        assert_eq!(args(&rig.events(), "tab.rename"), json!({"label": label}));
    }
    app.resize(90, 20);
    app.input("p1", commit("x"));
    let events = rig.wait("the input", |events| {
        events.iter().any(|e| matches!(e, Event::Received { .. }))
    });
    assert_eq!(args(&events, "resize"), json!({"columns": 90, "rows": 20}));
    let attach = args(&events, "attach");
    assert!(
        attach["columns"].is_u64() && attach["rows"].is_u64(),
        "{attach}"
    );
    let over = |events: &[Event]| {
        events.iter().rev().find_map(|event| match event {
            Event::Received { link, bytes, .. } => Some((*link, bytes.clone())),
            _ => None,
        })
    };
    // Herdr 1 has no bytes to show: keys and texts come by name.
    assert_eq!(over(&events), Some((attach["link"].as_u64(), None)));
    // A later connection has a greater number.
    drop(app);
    let app = Viewer::dial("h1");
    app.input("p1", commit("y"));
    let events = rig.wait("the next input", |events| {
        over(events).is_some_and(|(link, _)| link > attach["link"].as_u64())
    });
    assert_eq!(
        over(&events),
        Some((args(&events, "attach")["link"].as_u64(), None))
    );
}

#[test]
fn a_scroll_is_recorded_with_its_lines_and_direction() {
    let rig = Rig::start();
    let mut app = Viewer::dial("h1");
    app.run("p1", "lines 100");
    app.wait_line("00100 番号の行");
    for offset in [30, 10] {
        let scroll = json!({"pane_id": "p1", "offset_from_bottom": offset});
        app.request(Method::PaneScroll, scroll);
    }
    let scrolled = |events: &[Event]| -> Vec<(By, Option<f64>)> {
        let scrolls = events.iter().filter_map(|event| match event {
            Event::Scrolled { by, lines, .. } => Some((*by, *lines)),
            _ => None,
        });
        scrolls.collect()
    };
    let there = [(By::Host, Some(30.0)), (By::Host, Some(-20.0))];
    assert_eq!(scrolled(&rig.events()), there);
    assert_eq!(args(&rig.events(), "pane.scroll"), json!({"offset": 10}));
}

/// The kinds of message that answer one command, as they come.
fn answers(
    viewer: &mut Viewer,
    method: Method,
    params: Value,
    until: impl Fn(&[String]) -> bool,
) -> Vec<String> {
    let sent = viewer.client.handle.request(&viewer.boot, method, params);
    assert!(sent.is_ok());
    let mut came = Vec::new();
    while !until(&came) {
        let event = viewer.client.events.recv_timeout(Duration::from_secs(20));
        let event = event.unwrap_or_else(|e| panic!("{e} after {came:?}"));
        came.push(match &event {
            ClientEvent::Response { .. } => "reply".to_owned(),
            ClientEvent::Snapshot(board) => {
                let pane = board.focused_pane_id.clone();
                format!("snapshot {}", pane.unwrap_or_default())
            }
            _ => "surface".to_owned(),
        });
        viewer.live.apply(event);
    }
    came
}

#[test]
fn a_burst_shows_one_pane_answers_and_goes_on_to_the_next() {
    let rig = Rig::start();
    let mut app = Viewer::dial("h1");
    rig.act(r#"{"do":"arrange","host":"h1","spaces":3}"#);
    app.wait("the spaces", |live| {
        snapshot(live).is_some_and(|board| board.workspaces.len() == 3) && live.surface.is_some()
    });
    rig.act(r#"{"do":"fault","host":"h1","kind":"burst"}"#);
    let came = answers(
        &mut app,
        Method::PaneFocus,
        json!({"pane_id": "p2"}),
        |came| {
            came.iter().any(|one| one == "snapshot p3")
                && came.last().is_some_and(|one| one == "surface")
        },
    );
    // The surface of the arrangement may still have been on its way.
    let came: Vec<String> = came
        .into_iter()
        .skip_while(|one| one == "surface")
        .collect();
    assert_eq!(came, ["snapshot p2", "reply", "snapshot p3", "surface"]);
    assert_eq!(
        hosts_record(&rig.events(), "h1")[2..],
        [
            "sent snapshot",
            "fault burst",
            "sent snapshot",
            "answered pane.focus",
            "sent snapshot"
        ]
    );
    // Once: the next command is an ordinary one.
    app.request(Method::PaneFocus, json!({"pane_id": "p1"}));
    app.wait("p1", |live| focused(live) == Some("p1"));
}

#[test]
fn a_reply_without_a_snapshot_changes_nothing() {
    let rig = Rig::start();
    let mut app = Viewer::dial("h1");
    rig.act(r#"{"do":"fault","host":"h1","kind":"ack_only"}"#);
    let came = answers(
        &mut app,
        Method::PaneFocus,
        json!({"pane_id": "p1"}),
        |came| came.iter().any(|one| one == "reply"),
    );
    assert_eq!(came, ["reply"]);
    assert_eq!(
        hosts_record(&rig.events(), "h1"),
        ["sent snapshot", "fault ack_only", "answered pane.focus"]
    );
    let revision = snapshot(&app.live).map(|board| board.revision);
    app.request(Method::PaneFocus, json!({"pane_id": "p2"}));
    app.wait("p2", |live| focused(live) == Some("p2"));
    let next = snapshot(&app.live).map(|board| board.revision);
    assert_eq!(next, revision.map(|revision| revision + 1));
}

#[test]
fn the_snapshot_can_come_long_before_its_reply() {
    let rig = Rig::start();
    let mut app = Viewer::dial("h1");
    rig.act(r#"{"do":"arrange","host":"h1","panes":2}"#);
    app.wait("both panes", |live| {
        live.surface
            .as_ref()
            .is_some_and(|surface| surface.panes.len() == 2)
    });
    rig.act(r#"{"do":"delay","host":"h1","ms":400}"#);
    rig.act(r#"{"do":"fault","host":"h1","kind":"snapshot_first"}"#);
    let begun = Instant::now();
    let came = answers(
        &mut app,
        Method::PaneFocus,
        json!({"pane_id": "p2"}),
        |came| came.iter().any(|one| one == "reply"),
    );
    assert!(begun.elapsed() >= Duration::from_millis(400), "{came:?}");
    assert_eq!(came, ["snapshot p2", "surface", "reply"]);
    let events = rig.events();
    let did = hosts_record(&events, "h1");
    assert_eq!(
        did[did.len() - 3..],
        [
            "fault snapshot_first",
            "sent snapshot",
            "answered pane.focus"
        ]
    );
}

#[test]
fn a_slow_dial_takes_its_time_until_the_next_gesture() {
    let rig = Rig::start();
    rig.act(r#"{"do":"fault","host":"h1","kind":{"slow_dial":300}}"#);
    let begun = Instant::now();
    let app = Viewer::dial("h1");
    assert!(begun.elapsed() >= Duration::from_millis(300));
    assert_eq!(hosts_record(&rig.events(), "h1")[0], "fault slow_dial");
    drop(app);
    let open = serde_json::from_str(r#"{"do":"open","host":"h1"}"#);
    let open = open.unwrap_or_else(|e| panic!("{e}"));
    assert!(rig.practice.act(&open).is_ok());
    drop(Viewer::dial("h1"));
    let events = rig.events();
    let slow = hosts_record(&events, "h1")
        .into_iter()
        .filter(|did| *did == "fault slow_dial");
    assert_eq!(slow.count(), 1);
}

/// A datagram keeps the borders of one write, so the burst is seen to be one.
#[cfg(target_os = "linux")]
#[test]
fn a_burst_is_one_write() {
    use crate::device_check::tap::{Tape, tests::turn};
    use std::os::{fd::OwnedFd, unix::net::UnixDatagram};
    let _turn = turn();
    let _tape = Tape::start();
    let mut daemon = Herdr1::new("h1", Shared::default());
    let (app, end) = UnixDatagram::pair().unwrap_or_else(|e| panic!("{e}"));
    app.set_nonblocking(true).unwrap_or_else(|e| panic!("{e}"));
    let link = Link::new(7, UnixStream::from(OwnedFd::from(end)));
    let taken = daemon.dialed(link.unwrap_or_else(|e| panic!("{e}")));
    assert!(taken.is_some());
    let mut buffer = vec![0; 1 << 20];
    let mut writes = |daemon: &mut Herdr1, message| {
        daemon.message(7, Mail::Message(Box::new(message)));
        daemon.tick(Instant::now());
        let count = std::iter::from_fn(|| app.recv(&mut buffer).ok()).count();
        count
    };
    let hello = json!({"generation": ENDPOINT_PROTOCOL_GENERATION,
        "cell_width_px": 8, "cell_height_px": 16,
        "surface_size": {"cols": 20, "rows": 4}, "pixel_mouse": false,
        "direct_graphics": false, "endpoint_keybindings": false,
        "mouse_capture": false});
    let hello = ClientMessage::EndpointControl {
        kind: ENDPOINT_HELLO_KIND.into(),
        data: hello.to_string(),
    };
    assert!(
        writes(&mut daemon, hello) >= 3,
        "welcome, snapshot, surface"
    );
    let focus = |pane: &str| ClientMessage::ClientShellEndpointRequest {
        boot_id: "h1-boot-1".into(),
        request: json!({"id": "1", "method": "pane.focus", "params": {"pane_id": pane}})
            .to_string(),
    };
    assert!(
        writes(&mut daemon, focus("p2")) >= 3,
        "one for each message"
    );
    daemon.act(&Act::Fault {
        host: "h1".into(),
        kind: FaultKind::Burst,
    });
    assert_eq!(writes(&mut daemon, focus("p1")), 1);
}

#[test]
fn an_arrangement_has_its_panes_marks_lines_and_agents() {
    let rig = Rig::start();
    let mut app = Viewer::dial("h1");
    app.resize(120, 30);
    rig.act(r#"{"do":"arrange","host":"h1","spaces":3,"tabs":3,"panes":4,"agents":7,"lines":40}"#);
    app.wait("four panes", |live| {
        live.surface
            .as_ref()
            .is_some_and(|surface| surface.panes.len() == 4 && surface.frame.width == 120)
    });
    assert_eq!(panes(&app), ["p1", "p2", "p3", "p4"]);
    // 1 | 2 over 3 | 4, in columns of one width.
    let places: Vec<(u16, u16)> = app
        .panes()
        .iter()
        .map(|pane| (pane.rect.x, pane.rect.y))
        .collect();
    assert_eq!(places, [(0, 0), (40, 0), (40, 15), (80, 0)]);
    let frame = app
        .live
        .surface
        .as_ref()
        .map(|surface| surface.frame.clone());
    let frame = frame.unwrap_or_else(|| panic!("no frame"));
    for (pane, id) in app.panes().iter().zip(["p1", "p2", "p3", "p4"]) {
        let inner = pane.inner_rect;
        let shown = rows(&frame, (inner.x, inner.y, inner.width, inner.height));
        let marks: Vec<&str> = shown
            .iter()
            .flat_map(|row| crate::device_check::practice::marks::words(row))
            .collect();
        assert_eq!(marks, ["h1/t1", &format!("h1/{id}")], "{shown:?}");
        assert!(shown.iter().any(|row| row == "00040 番号の行"), "{shown:?}");
        assert!(
            shown.iter().any(|row| *row == format!("h1/{id} $")),
            "{shown:?}"
        );
    }
    let board = snapshot(&app.live).unwrap_or_else(|| panic!("no board"));
    let tabs: Vec<(&str, &str)> = board
        .tabs
        .iter()
        .map(|tab| (tab.workspace_id.as_str(), tab.tab_id.as_str()))
        .collect();
    assert_eq!(
        tabs,
        [
            ("w1", "t1"),
            ("w1", "t2"),
            ("w1", "t3"),
            ("w2", "t4"),
            ("w3", "t5")
        ]
    );
    assert_eq!(board.focused_pane_id.as_deref(), Some("p1"));
    let agents: Vec<&str> = board
        .agents
        .iter()
        .map(|agent| agent.pane_id.as_str())
        .collect();
    assert_eq!(agents, ["p1", "p2", "p3", "p4", "p5", "p6", "p7"]);
    // What the app opens next has the next numbers.
    app.request(Method::TabCreate, json!({"workspace_id": "w1"}));
    app.wait("the new tab", |live| focused(live) == Some("p9"));
    // And the next gesture starts as every one does.
    let open = serde_json::from_str(r#"{"do":"open","host":"h1"}"#);
    let open = open.unwrap_or_else(|e| panic!("{e}"));
    assert!(rig.practice.act(&open).is_ok());
    app.wait("the first board", |live| {
        snapshot(live).is_some_and(|board| {
            board.workspaces.len() == 2 && board.agents.is_empty() && board.tabs.len() == 2
        }) && focused(live) == Some("p1")
    });
}

#[test]
fn an_agents_end_is_told_unless_somebody_looks_at_its_tab() {
    let rig = Rig::start();
    let mut app = Viewer::dial("h1");
    let agent = |pane: &str, state: &str| {
        rig.act(&format!(
            r#"{{"do":"agent","host":"h1","pane":"{pane}","state":"{state}"}}"#
        ));
    };
    let told = |event: &ClientEvent| match event {
        ClientEvent::Message(ServerMessage::SemanticNotification(told)) => {
            Some((told.kind, told.pane_id.clone()))
        }
        _ => None,
    };
    let status = |live: &crate::live::Live, pane: &str| {
        let board = snapshot(live)?;
        let agent = board.agents.iter().find(|agent| agent.pane_id == pane)?;
        Some(agent.agent_status)
    };
    use sheprd_client::protocol::AgentStatus;
    agent("p1", "working");
    app.wait("the agent", |live| {
        status(live, "p1") == Some(AgentStatus::Working)
    });
    agent("p1", "done");
    app.wait("its end", |live| {
        status(live, "p1") == Some(AgentStatus::Done)
    });
    agent("p2", "blocked");
    // The tab behind is not looked at; the one in front is, until the app
    // says that the user left.
    let mut kinds = Vec::new();
    let next = |app: &mut Viewer| loop {
        let event = app.client.events.recv_timeout(Duration::from_secs(20));
        let event = event.unwrap_or_else(|e| panic!("{e}"));
        let found = told(&event);
        app.live.apply(event);
        if let Some(found) = found {
            return found;
        }
    };
    kinds.push(next(&mut app));
    assert!(app.client.handle.set_focus(&app.boot, false).is_ok());
    rig.wait("the blur", |events| {
        events
            .iter()
            .any(|e| matches!(e, Event::Request { method, .. } if method == "blur"))
    });
    agent("p1", "working");
    agent("p1", "idle");
    kinds.push(next(&mut app));
    assert_eq!(
        kinds,
        [
            (Kind::NeedsAttention, Some("p2".to_owned())),
            (Kind::Finished, Some("p1".to_owned()))
        ]
    );
    let events = rig.events();
    let mut did = hosts_record(&events, "h1");
    did.retain(|did| *did != "sent snapshot");
    assert_eq!(
        did,
        [
            "agent p1 working",
            "agent p1 done",
            "withheld finished",
            "agent p2 blocked",
            "notified needs_attention",
            "agent p1 working",
            "agent p1 idle",
            "notified finished",
        ]
    );
    agent("p9", "idle");
    rig.wait_did("h1", "failed agent p9 idle");
}

#[test]
fn a_block_is_told_with_its_place_and_again_when_that_changes() {
    let rig = Rig::start();
    let mut app = Viewer::dial("h1");
    rig.act(r#"{"do":"arrange","host":"h1","panes":2}"#);
    app.wait("both panes", |live| {
        live.surface
            .as_ref()
            .is_some_and(|surface| surface.panes.len() == 2)
    });
    rig.act(r#"{"do":"shell","host":"h1","line":"block mixed","pane":"p2"}"#);
    let blocks = |events: &[Event]| -> Vec<Spot> {
        let blocks = events.iter().filter_map(|event| match event {
            Event::Host {
                did,
                spot: Some(spot),
                ..
            } if did == "block" => Some(spot.clone()),
            _ => None,
        });
        blocks.collect()
    };
    let first = blocks(&rig.wait("the block", |events| !blocks(events).is_empty()));
    let pane = app.panes().into_iter().find(|pane| pane.pane_id == "p2");
    let inner = pane.unwrap_or_else(|| panic!("no p2")).inner_rect;
    assert_eq!(
        first,
        [Spot {
            pane: "p2".into(),
            row: inner.y + 5,
            column: inner.x,
            columns: inner.width,
            text: first[0].text.clone(),
        }]
    );
    // The place is where the picture has it.
    app.wait_block(&first[0], "mixed");
    // A wider window wraps it elsewhere.
    app.resize(140, 30);
    let moved = blocks(&rig.wait("the new place", |events| blocks(events).len() > 1));
    assert!(moved[1].columns > first[0].columns && moved[1].column > first[0].column);
    app.wait_block(moved.last().unwrap_or(&first[0]), "mixed");
    // A text with control sequences is not laid out by the judge.
    rig.act(r#"{"do":"print","host":"h1","text":"plain words\n"}"#);
    rig.act("{\"do\":\"print\",\"host\":\"h1\",\"text\":\"\\u001b[1mbold\\u001b[0m\\n\"}");
    rig.wait("both texts", |events| {
        let did = hosts_record(events, "h1").into_iter();
        did.filter(|did| *did == "print").count() == 2
    });
    app.input("p1", press(ClientKeyCode::Enter, 0));
    rig.received(1);
    let last = blocks(&rig.events());
    assert_eq!(
        last[moved.len()..]
            .iter()
            .map(|spot| spot.pane.as_str())
            .collect::<Vec<_>>(),
        ["p1"]
    );
}

/// Longer than [`Rig::wait`] waits, so what it holds back is seen to be lost.
const FOREVER: u64 = 60_000;

fn open(rig: &Rig) {
    let open = serde_json::from_str(r#"{"do":"open","host":"h1"}"#);
    let opened = rig.practice.act(&open.unwrap_or_else(|e| panic!("{e}")));
    assert!(matches!(opened, Ok(false)), "{opened:?}");
}

/// A delay belongs to its gesture, and so does a command it still holds: it
/// must neither change the next gesture's board nor hold its commands back.
#[test]
fn a_command_that_still_waits_is_answered_before_the_next_gesture() {
    let rig = Rig::start();
    let mut app = Viewer::dial("h1");
    rig.act(&format!(r#"{{"do":"delay","host":"h1","ms":{FOREVER}}}"#));
    let split = json!({"target_pane_id": "p1", "direction": "right"});
    let sent = app
        .client
        .handle
        .request(&app.boot, Method::PaneSplit, split);
    assert!(sent.is_ok());
    rig.wait("the command", |events| {
        events
            .iter()
            .any(|e| matches!(e, Event::Request { method, .. } if method == "pane.split"))
    });
    open(&rig);
    app.request(Method::PaneFocus, json!({"pane_id": "p2"}));
    app.wait("p2", |live| focused(live) == Some("p2"));
    let board = snapshot(&app.live).map(|board| board.panes.len());
    assert_eq!(board, Some(2), "as every gesture starts");
    let events = rig.events();
    let did = hosts_record(&events, "h1");
    let at = |wanted: &str| did.iter().position(|did| *did == wanted);
    assert!(at("answered pane.split") < at("open"), "{did:?}");
}

/// What the vocabulary calls a slow dial lasts until the next `open`, also when
/// the daemon is started again in between: that is when the app dials.
#[test]
fn a_dial_stays_slow_over_a_restart() {
    let rig = Rig::start();
    for host in ["h1", "h2"] {
        let fault = r#""kind":{"slow_dial":1}"#;
        rig.act(&format!(r#"{{"do":"fault","host":"{host}",{fault}}}"#));
        rig.act(&format!(r#"{{"do":"restart","host":"{host}"}}"#));
        rig.wait_did(host, "restart");
    }
    drop(Viewer::dial("h1"));
    let core = crate::device_check::practice::dial_herdr2("h2", "default");
    assert!(core.is_ok());
    for host in ["h1", "h2"] {
        rig.wait_did(host, "fault slow_dial");
    }
}

/// The record says what went out. Without a viewer nothing did.
#[test]
fn nothing_is_recorded_as_sent_while_nobody_is_connected() {
    let rig = Rig::start();
    for act in [
        r#"{"do":"focus_pane","host":"h1","pane":"p2"}"#,
        r#"{"do":"agent","host":"h1","pane":"p1","state":"blocked"}"#,
    ] {
        rig.act(act);
    }
    let events = rig.wait("both acts", |events| {
        hosts_record(events, "h1").contains(&"agent p1 blocked")
    });
    drop(events);
    // The next act comes after all that the one before it did.
    rig.act(r#"{"do":"refuse","host":"h1"}"#);
    rig.wait_did("h1", "refuse");
    assert_eq!(
        hosts_record(&rig.events(), "h1"),
        ["focus_pane p2", "agent p1 blocked", "refuse"]
    );
}

/// A host arranged before the app comes (after a relaunch, or behind the shown
/// one) has the same screen as one arranged under its eyes.
#[test]
fn an_arrangement_looks_the_same_however_often_it_is_made() {
    let rig = Rig::start();
    let plan = r#"{"do":"arrange","host":"h1","panes":4,"lines":40}"#;
    rig.act(plan);
    rig.wait_did("h1", "arrange");
    let shown = |app: &mut Viewer| {
        app.wait("four panes", |live| {
            live.surface
                .as_ref()
                .is_some_and(|surface| surface.panes.len() == 4 && surface.frame.width == 120)
        });
        let scroll: Vec<_> = app.panes().into_iter().map(|pane| pane.scroll).collect();
        (app.lines(), scroll)
    };
    let mut app = Viewer::dial("h1");
    app.resize(120, 50);
    let first = shown(&mut app);
    for _ in 0..2 {
        open(&rig);
        app.wait("the first board", |live| {
            live.surface
                .as_ref()
                .is_some_and(|surface| surface.panes.len() == 1)
        });
        rig.act(plan);
        let (lines, scroll) = shown(&mut app);
        assert_eq!(lines, first.0);
        assert_eq!(scroll, first.1);
    }
}

/// Its socket fills up, the more so on macOS with its 8 KiB. That may cost the
/// others the time until the host gives it up, and nothing else.
#[test]
fn a_viewer_that_reads_nothing_loses_only_its_own_link() {
    let rig = Rig::start();
    let mut app = Viewer::dial("h1");
    let stream = rig.practice.dial("h1", super::super::super::HERDR1);
    let stream = stream.map(super::super::super::Dialed::wait);
    let mut stream = stream.unwrap_or_else(|e| panic!("{e}"));
    let hello = json!({"generation": ENDPOINT_PROTOCOL_GENERATION,
        "cell_width_px": 8, "cell_height_px": 16,
        "surface_size": {"cols": 80, "rows": 24}, "pixel_mouse": false,
        "direct_graphics": false, "endpoint_keybindings": false,
        "mouse_capture": false});
    let hello = ClientMessage::EndpointControl {
        kind: ENDPOINT_HELLO_KIND.into(),
        data: hello.to_string(),
    };
    let hello = encode_message(&hello, MAX_FRAME_SIZE).unwrap_or_else(|e| panic!("{e}"));
    let sent = stream.write_all(&hello);
    sent.unwrap_or_else(|e| panic!("{e}"));
    let attached = |events: &[Event]| {
        let attach = |e: &&Event| matches!(e, Event::Request { method, .. } if method == "attach");
        events.iter().filter(attach).count()
    };
    rig.wait("both viewers", |events| attached(events) == 2);
    app.run("p1", "flood 100000000");
    // The other one reads all the time, as the app does.
    app.wait("the end of the one that reads nothing", |_| {
        rig.events()
            .iter()
            .any(|e| matches!(e, Event::Request { method, .. } if method == "detach"))
    });
    app.input("p1", press(ClientKeyCode::Char('c'), 2));
    app.run("p1", "echo still here");
    app.wait_line("still here");
    // A burst is one write of several messages, and ends no other link either.
    rig.act(r#"{"do":"fault","host":"h1","kind":"burst"}"#);
    app.request(Method::PaneFocus, json!({"pane_id": "p2"}));
    assert!(app.live.connected);
    drop(stream);
}

/// A space, a tab and a pane with the names that a gesture looks for.
#[test]
fn an_arrangement_has_the_names_of_the_gesture() {
    let rig = Rig::start();
    let mut app = Viewer::dial("h1");
    rig.act(
        r#"{"do":"arrange","host":"h1","spaces":2,"panes":2,
            "names":{"s2":"プロ","t1":"mikan","p2":"mikan momo"}}"#,
    );
    app.wait("the names", |live| {
        live.snapshot.as_ref().is_some_and(|board| {
            board.workspaces.iter().any(|space| space.label == "プロ")
                && board.tabs.iter().any(|tab| tab.label == "mikan")
                && (board.panes.iter()).any(|pane| pane.label.as_deref() == Some("mikan momo"))
        })
    });
    // A name that somebody gave is no automatic one: its field does not open empty.
    let live = &app.live;
    let board = snapshot(live).unwrap_or_else(|| panic!("no board"));
    let own = |label: &str| {
        let spaces = (board.workspaces.iter()).map(|space| (&space.label, space.custom_label));
        let tabs = board.tabs.iter().map(|tab| (&tab.label, tab.custom_label));
        spaces.chain(tabs).find(|(name, _)| *name == label)
    };
    for name in ["プロ", "mikan"] {
        assert_eq!(own(name).map(|(_, own)| own), Some(true), "{name}");
    }
    assert_eq!(own("t2").map(|(_, own)| own), Some(false));
}

/// A gesture about a host that yebisu never reached finds it away, and it comes back
/// when the hand did its part.
#[test]
fn a_host_that_is_away_from_the_start_refuses_until_it_is_back() {
    let rig = Rig::start();
    let open = |text: &str| {
        let act = serde_json::from_str(text).unwrap_or_else(|e| panic!("{text}: {e}"));
        // The app's part of it is none of this test's.
        assert!(rig.practice.act(&act).is_ok_and(|done| !done));
    };
    open(r#"{"do":"open","host":"h1c","away":true}"#);
    rig.wait_did("h1c", "open");
    assert!(crate::device_check::practice::is_away("h1c"));
    assert!(crate::device_check::practice::dial_herdr1("h1c").is_err());
    rig.act(r#"{"do":"restore","host":"h1c"}"#);
    rig.wait_did("h1c", "restore");
    drop(Viewer::dial("h1c"));
    open(r#"{"do":"open","host":"h1c"}"#);
    assert!(!crate::device_check::practice::is_away("h1c"));
}
