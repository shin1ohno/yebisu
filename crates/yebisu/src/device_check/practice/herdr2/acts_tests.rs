//! Receipts, arrangements, agents and long histories of the Herdr 2 host,
//! through the production client.
use super::{
    super::{
        super::tests::{Rig, commit, hosts_record, press, requests},
        tests::{Viewer, dial},
    },
    *,
};
use sheprd_backend::{AgentStatus, Backend as _, ClientKeyCode, Spawn, TerminalId};
use yebisu_check::event::Event;

fn open(rig: &Rig) {
    let open = serde_json::from_str(r#"{"do":"open","host":"h2"}"#);
    let opened = rig.practice.act(&open.unwrap_or_else(|e| panic!("{e}")));
    assert!(matches!(opened, Ok(false)), "{opened:?}");
}

/// The bytes of the inputs so far, and the connection they came over.
fn came(events: &[Event]) -> Vec<(Option<u64>, Option<String>)> {
    let received = events.iter().filter_map(|event| match event {
        Event::Received { link, bytes, .. } => Some((*link, bytes.clone())),
        _ => None,
    });
    received.collect()
}

fn link(events: &[Event]) -> Option<u64> {
    events.iter().rev().find_map(|event| match event {
        Event::Request { method, args, .. } if method == "attach" => args["link"].as_u64(),
        _ => None,
    })
}

fn args<'a>(events: &'a [Event], called: &str) -> Vec<&'a Map<String, Value>> {
    let asked = events.iter().filter_map(|event| match event {
        Event::Request { method, args, .. } if method == called => Some(args),
        _ => None,
    });
    asked.collect()
}

#[test]
fn return_and_its_relatives_are_recorded_and_shown_byte_by_byte() {
    let rig = Rig::start();
    let core = dial();
    let mut app = Viewer::attach(&core, "p1", 80, 24);
    app.run("returns");
    app.wait_line(">");
    let before = came(&rig.received_events(2)).len();
    // Shift 1, Control 2, Option 4.
    for modifiers in [0, 2, 3, 1, 4, 5] {
        app.input(press(ClientKeyCode::Enter, modifiers));
    }
    let events = rig.received_events(before + 6);
    let first = link(&events);
    let hex = |text: &str| Some(text.bytes().map(|byte| format!("{byte:02x}")).collect());
    let wanted = [
        "\r",
        "\u{1b}[13;5u",
        "\u{1b}[13;6u",
        "\u{1b}[13;2u",
        "\u{1b}[13;3u",
        "\u{1b}[13;4u",
    ];
    assert_eq!(
        came(&events)[before..],
        wanted.map(|bytes| (first, hex(bytes)))
    );
    app.wait("the last row", |app| {
        app.lines().iter().any(|line| line.contains("ESC [13;4u"))
    });
    // What comes over the next connection says so.
    drop((app, core));
    let core = dial();
    let mut app = Viewer::attach(&core, "p2", 80, 24);
    app.input(commit("x"));
    let events = rig.received_events(before + 7);
    assert_eq!(came(&events).last(), Some(&(link(&events), hex("x"))));
    assert!(link(&events) > first);
}

#[test]
fn a_command_is_answered_by_name_and_an_attach_says_what_it_asks_for() {
    let rig = Rig::start();
    let core = dial();
    let _app = Viewer::attach(&core, "p1", 90, 30);
    assert!(core.spawn(&Spawn::default()).is_ok());
    let gone = TerminalId::new("p9").unwrap_or_else(|e| panic!("{e}"));
    assert!(core.kill(&gone).is_err());
    let events = rig.events();
    let attach = args(&events, "terminal.attach");
    assert_eq!(
        (&attach[0]["columns"], &attach[0]["rows"]),
        (&json!(90), &json!(30))
    );
    assert_eq!(
        attach[0]["history"],
        json!(crate::core::history::CORE_ATTACH_HISTORY_LINES)
    );
    assert_eq!(
        hosts_record(&events, "h2"),
        [
            "answered terminal.attach",
            "answered terminal.run",
            "refused terminal.kill"
        ]
    );
}

#[test]
fn an_arrangement_is_a_document_of_running_terminals() {
    let rig = Rig::start();
    let core = dial();
    let mut app = Viewer::attach(&core, "p1", 80, 24);
    rig.act(r#"{"do":"arrange","host":"h2","spaces":2,"tabs":2,"panes":4,"agents":3,"lines":50}"#);
    app.wait_line("【h2/t1】 【h2/p1】");
    app.wait_line("00050 番号の行");
    // The connection stays, as when another machine changes the document.
    assert!(!app.lost);
    let (doc, version) = core_doc(&core);
    assert_eq!(version, 2);
    let terminals = |tab: &Value| -> Vec<String> {
        let text = tab.to_string();
        let parts = text.split("\"terminal\":\"").skip(1);
        parts
            .filter_map(|part| part.split('"').next().map(str::to_owned))
            .collect()
    };
    let spaces = doc["spaces"].as_array().cloned().unwrap_or_default();
    let tabs: Vec<Vec<Vec<String>>> = spaces
        .iter()
        .map(|space| {
            space["tabs"]
                .as_array()
                .into_iter()
                .flatten()
                .map(terminals)
                .collect()
        })
        .collect();
    let named = |panes: &[&str]| {
        panes
            .iter()
            .map(|pane| (*pane).to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        tabs,
        [
            vec![named(&["p1", "p2", "p3", "p4"]), named(&["p5"])],
            vec![named(&["p6"])]
        ]
    );
    let listed = core.terminals().unwrap_or_else(|e| panic!("{e}"));
    let states: Vec<(&str, AgentStatus)> = listed
        .iter()
        .map(|one| (one.id.as_str(), one.agent))
        .collect();
    let (idle, none) = (AgentStatus::Idle, AgentStatus::Unknown);
    assert_eq!(
        states,
        [
            ("p1", idle),
            ("p2", idle),
            ("p3", idle),
            ("p4", none),
            ("p5", none),
            ("p6", none)
        ]
    );
    let mut behind = Viewer::attach(&core, "p6", 80, 24);
    behind.wait_line("【h2/t3】 【h2/p6】");
    rig.act(r#"{"do":"agent","host":"h2","pane":"p2","state":"blocked"}"#);
    rig.wait_did("h2", "agent p2 blocked");
    let listed = core.terminals().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(listed[1].agent, AgentStatus::Blocked);
    // A gesture that starts after it needs a new core: the link ends.
    assert!(!crate::device_check::practice::starts_again("h2"));
    open(&rig);
    assert!(crate::device_check::practice::starts_again("h2"));
    app.wait("the end of the link", |app| app.lost);
    let core = dial();
    assert_eq!(core.terminals().map(|list| list.len()).ok(), Some(2));
    assert_eq!(core_doc(&core).1, version + 1);
    // The next one finds it as it starts, and the link stays.
    open(&rig);
    assert!(!crate::device_check::practice::starts_again("h2"));
    assert!(core.terminals().is_ok());
}

fn core_doc(core: &sheprd_core_client::CoreBackend) -> (Value, u64) {
    let doc = core
        .core()
        .doc_get("herdr-app")
        .unwrap_or_else(|e| panic!("{e}"));
    (doc.value, doc.version)
}

#[test]
fn a_plan_of_one_pane_ends_the_terminal_it_does_not_name() {
    let rig = Rig::start();
    let core = dial();
    rig.act(r#"{"do":"arrange","host":"h2"}"#);
    rig.wait_did("h2", "arrange");
    let live = || {
        let listed = core.terminals().unwrap_or_else(|e| panic!("{e}"));
        listed
            .into_iter()
            .map(|one| one.id.as_str().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(live(), ["p1"]);
}

/// More than the app keeps, so what it asks for when it attaches is what it
/// gets: the newest rows, whole.
#[test]
fn a_long_history_is_kept_and_the_newest_part_is_sent() {
    let rig = Rig::start();
    let core = dial();
    rig.act(r#"{"do":"arrange","host":"h2","lines":12000}"#);
    rig.wait_did("h2", "arrange");
    let mut app = Viewer::attach(&core, "p1", 60, 20);
    app.wait_line("12000 番号の行");
    app.wait("the whole history", |app| {
        app.history == crate::core::history::CORE_ATTACH_HISTORY_LINES as usize
    });
}

#[test]
fn a_block_is_told_where_the_app_lays_its_pane_out() {
    let rig = Rig::start();
    let core = dial();
    rig.act(r#"{"do":"arrange","host":"h2","panes":3}"#);
    rig.wait_did("h2", "arrange");
    let _left = Viewer::attach(&core, "p1", 40, 31);
    let _upper = Viewer::attach(&core, "p2", 39, 15);
    let mut lower = Viewer::attach(&core, "p3", 39, 15);
    rig.act(r#"{"do":"shell","host":"h2","line":"block wide","pane":"p3"}"#);
    let block = |events: &[Event]| {
        events.iter().rev().find_map(|event| match event {
            Event::Host {
                spot: Some(spot), ..
            } => Some(spot.clone()),
            _ => None,
        })
    };
    let spot = block(&rig.wait("the block", |events| block(events).is_some()));
    let wanted = Spot {
        pane: "p3".into(),
        row: 16 + 5,
        column: 41,
        columns: 39,
        text: spot.as_ref().and_then(|spot| spot.text.clone()),
    };
    assert_eq!(spot, Some(wanted));
    lower.wait("the block", |app| app.lines()[5].starts_with("日本語 ABC"));
    assert!(requests(&rig.events(), "h2").contains(&("terminal.attach", "p3")));
}

/// An agent of the gesture before would stand in the sidebar of the next one.
#[test]
fn an_agent_ends_with_its_gesture() {
    let rig = Rig::start();
    drop(dial());
    rig.act(r#"{"do":"agent","host":"h2","pane":"p1","state":"working"}"#);
    rig.wait_did("h2", "agent p1 working");
    open(&rig);
    rig.wait_did("h2", "open");
    let listed = dial().terminals().unwrap_or_else(|e| panic!("{e}"));
    let agents: Vec<AgentStatus> = listed.iter().map(|one| one.agent).collect();
    assert_eq!(agents, [AgentStatus::Unknown, AgentStatus::Unknown]);
}

/// A command that still waits for a delay would change the terminals of the
/// next gesture, so that one gets a new core.
#[test]
fn a_command_that_still_waits_ends_with_its_gesture() {
    let rig = Rig::start();
    let core = dial();
    rig.act(r#"{"do":"delay","host":"h2","ms":60000}"#);
    rig.wait_did("h2", "delay 60000");
    std::thread::scope(|scope| {
        let waits = scope.spawn(|| core.spawn(&Spawn::default()).is_err());
        rig.wait("the command", |events| {
            requests(events, "h2")
                .iter()
                .any(|(method, _)| *method == "terminal.run")
        });
        open(&rig);
        assert!(crate::device_check::practice::starts_again("h2"));
        rig.wait_did("h2", "open");
        let core = dial();
        assert!(core.spawn(&Spawn::default()).is_ok(), "it waits no more");
        assert_eq!(core.terminals().map(|all| all.len()).ok(), Some(3));
        assert!(waits.join().is_ok_and(|refused| refused));
    });
}

/// The session takes the app's picture for the new one by the document's
/// version, so a core that starts again must not count from one.
#[test]
fn a_document_is_newer_than_all_before_it() {
    let rig = Rig::start();
    rig.act(r#"{"do":"arrange","host":"h2","tabs":3}"#);
    rig.wait_did("h2", "arrange");
    let before = core_doc(&dial()).1;
    open(&rig);
    rig.wait_did("h2", "open");
    let after = core_doc(&dial()).1;
    assert!(after > before, "{after} is not after {before}");
}

/// The first arrangement finds terminals with the app's size, the next one
/// starts its own. Both look the same once the app has them.
#[test]
fn an_arrangement_looks_the_same_however_often_it_is_made() {
    let rig = Rig::start();
    let plan = r#"{"do":"arrange","host":"h2","panes":3,"lines":40}"#;
    let shown = |core: &sheprd_core_client::CoreBackend| {
        ["p1", "p2", "p3"].map(|pane| {
            let mut app = Viewer::attach(core, pane, 50, 40);
            app.wait_line(&format!("h2/{pane} $"));
            app.wait_line("00040 番号の行");
            (app.lines(), app.history)
        })
    };
    let core = dial();
    let sized = ["p1", "p2"].map(|pane| Viewer::attach(&core, pane, 50, 40));
    rig.act(plan);
    rig.wait_did("h2", "arrange");
    let first = shown(&core);
    drop((sized, core));
    for _ in 0..2 {
        open(&rig);
        rig.wait_did("h2", "open");
        rig.act(plan);
        rig.wait("the plan", |events| {
            let did = hosts_record(events, "h2");
            did.last() == Some(&"arrange")
        });
        let core = dial();
        assert_eq!(shown(&core), first);
    }
}

/// An image whose answer is held back, until the session lets it go, and one that is
/// never answered, while everything else goes on.
#[test]
fn an_image_waits_for_its_answer_and_nothing_else_does() {
    let rig = Rig::start();
    let core = dial();
    let image = super::super::super::tests::png(4, 3);
    rig.act(r#"{"do":"fault","host":"h2","kind":{"hold_upload":60000}}"#);
    std::thread::scope(|scope| {
        let upload = scope.spawn(|| core.core().put("p1", "paste.png", &image).map(|_| ()));
        rig.wait_did("h2", "fault hold_upload");
        assert!(core.terminals().is_ok(), "the host answers the rest");
        assert!(!upload.is_finished());
        rig.act(r#"{"do":"let_go","host":"h2"}"#);
        assert!(upload.join().is_ok_and(|done| done.is_ok()));
    });
    rig.act(r#"{"do":"fault","host":"h2","kind":"lose_upload"}"#);
    std::thread::scope(|scope| {
        let upload = scope.spawn(|| core.core().put("p1", "paste.png", &image).map(|_| ()));
        rig.wait_did("h2", "fault lose_upload");
        assert!(!upload.is_finished());
        // The next one is answered, also over the same link.
        assert!(core.core().put("p1", "paste.png", &image).is_ok());
        // Its end ends the one that waits.
        rig.act(r#"{"do":"drop","host":"h2"}"#);
        assert!(upload.join().is_ok_and(|done| done.is_err()));
    });
}

/// A host that hangs: its link stands and says nothing, and a new one works.
#[test]
fn a_silent_host_keeps_its_link_and_answers_a_new_one() {
    let rig = Rig::start();
    let hangs = dial();
    assert!(hangs.terminals().is_ok());
    rig.act(r#"{"do":"fault","host":"h2","kind":"silent"}"#);
    rig.wait_did("h2", "fault silent");
    std::thread::scope(|scope| {
        let asks = scope.spawn(|| hangs.spawn(&Spawn::default()).map(|_| ()));
        // The host did it and wrote its answer to nobody. One that came would be read
        // before the end of the link.
        rig.wait_did("h2", "answered terminal.run");
        assert!(dial().terminals().is_ok(), "a new link is as ever");
        rig.act(r#"{"do":"drop","host":"h2"}"#);
        assert!(asks.join().is_ok_and(|asked| asked.is_err()));
    });
    open(&rig);
    assert!(crate::device_check::practice::was_silent("h2"));
}
