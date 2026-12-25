//! The Herdr 2 protocol, held to what the pinned client accepts.
mod demo_support;

use demo_support::{
    ENTER, ESC, Outcome, paste,
    peer::{CLOSE, DATA, Peer, RESIZE, WINDOW, encode},
    screen::Screen,
};
use serde_json::{Value, json};
use yebisu_parity::demo::{self, DemoHerd, wire::Session};

/// `Method::ALL` of the pinned client.
const METHODS: [&str; 10] = [
    "doc.get",
    "doc.set",
    "events.subscribe",
    "hello",
    "terminal.attach",
    "terminal.get",
    "terminal.kill",
    "terminal.list",
    "terminal.put",
    "terminal.run",
];

#[test]
fn hello_passes_the_pinned_check() -> Outcome {
    let mut herd = DemoHerd::new(0);
    let (_, hello) = Peer::connect(&mut herd)?;
    assert_eq!(hello["generation"], 1);
    assert_eq!(hello["framed"], true);
    assert_eq!(hello["version"], "0.1.13");
    assert_eq!(hello["core"]["name"], "studio");
    assert!(
        hello["core"]["id"]
            .as_str()
            .is_some_and(|id| !id.is_empty())
    );
    let methods = hello["methods"].as_array().ok_or("no methods")?;
    for method in METHODS {
        assert!(methods.contains(&json!(method)), "{method}");
    }
    Ok(())
}

#[test]
fn hello_may_arrive_byte_by_byte_with_a_frame_behind_it() -> Outcome {
    let mut herd = DemoHerd::new(0);
    let mut session = Session::new();
    let hello =
        r#"{"jsonrpc":"2.0","id":0,"method":"hello","params":{"framed":true,"generation":1}}"#;
    let list = r#"{"jsonrpc":"2.0","id":5,"method":"terminal.list","params":{"all":false}}"#;
    let bytes = [hello.as_bytes(), b"\n", &encode(0, DATA, list.as_bytes())].concat();
    for byte in bytes {
        session.feed(&mut herd, &[byte])?;
    }
    let out = session.take(usize::MAX);
    let line = out.iter().position(|b| *b == b'\n').ok_or("no line")?;
    assert_eq!(out[line + 1..line + 6], [0, 0, 0, 0, DATA]);
    let answer: Value = serde_json::from_slice(&out[line + 10..])?;
    assert_eq!(answer["id"], 5);
    Ok(())
}

#[test]
fn a_wrong_start_ends_the_connection() {
    let mut herd = DemoHerd::new(0);
    for start in [
        b"GET / HTTP/1.1\r\n\r\n".to_vec(),
        b"\n".to_vec(),
        br#"{"id":0,"method":"terminal.list"}"#.iter().chain(b"\n").copied().collect(),
        br#"{"id":0,"method":"hello","params":{"framed":false,"generation":1}}"#
            .iter()
            .chain(b"\n")
            .copied()
            .collect(),
        vec![b'x'; 70 << 10],
    ] {
        let mut session = Session::new();
        assert!(session.feed(&mut herd, &start).is_err());
        assert!(session.feed(&mut herd, b"more").is_err(), "stays ended");
    }
}

#[test]
fn a_broken_frame_ends_the_connection() -> Outcome {
    let mut herd = DemoHerd::new(0);
    let too_large = [&1u32.to_le_bytes()[..], &[DATA], &u32::MAX.to_le_bytes()].concat();
    for bytes in [too_large, encode(1, 9, b"")] {
        let (mut peer, _) = Peer::connect(&mut herd)?;
        assert!(peer.session.feed(&mut herd, &bytes).is_err());
    }
    Ok(())
}

#[test]
fn list_has_the_records_the_client_reads() -> Outcome {
    let mut herd = DemoHerd::new(0);
    let (mut peer, _) = Peer::connect(&mut herd)?;
    let list = peer.ok(&mut herd, "terminal.list", json!({"all": false}))?;
    let terminals = list["terminals"].as_array().ok_or("no list")?;
    assert_eq!(terminals.len(), 9);
    let first = &terminals[0];
    assert_eq!(first["address"], "t1");
    assert_eq!(first["state"], "live");
    assert_eq!(first["status"]["app"], "claude");
    assert_eq!(first["status"]["state"], "blocked");
    assert_eq!(first["status"]["kind"], "permission");
    assert!(first["status"]["msg"].is_string());
    assert!(first["pid"].is_i64() && first["foreground"]["pid"].is_i64());
    assert_eq!(first["foreground"]["name"], "claude");
    assert_eq!(terminals[1]["status"], Value::Null);
    assert_eq!(terminals[1]["foreground"]["argv"], json!(["zsh"]));
    assert_eq!(terminals[2]["status"]["progress"], 40);
    assert_eq!(terminals[5]["parent"], "lab/t2");
    let pids: std::collections::BTreeSet<_> =
        terminals.iter().filter_map(|t| t["pid"].as_i64()).collect();
    assert_eq!(pids.len(), 9, "one process each");

    peer.ok(&mut herd, "terminal.kill", json!({"terminal": "t2"}))?;
    let live = peer.ok(&mut herd, "terminal.list", json!({"all": false}))?;
    assert_eq!(live["terminals"].as_array().map(Vec::len), Some(8));
    assert_eq!(live["hidden_finished"], 1);
    let every = peer.ok(&mut herd, "terminal.list", json!({"all": true}))?;
    assert_eq!(every["terminals"][1]["state"], "finished");
    assert_eq!(every["terminals"][1]["reason"], "killed");
    Ok(())
}

#[test]
fn refusals_have_the_kinds_the_client_knows() -> Outcome {
    let mut herd = DemoHerd::new(0);
    let (mut peer, _) = Peer::connect(&mut herd)?;
    peer.ok(&mut herd, "terminal.kill", json!({"terminal": "t2"}))?;
    let mut kind = |method, params| peer.refused(&mut herd, method, params);
    assert_eq!(
        kind("terminal.get", json!({"terminal": "t99"}))?,
        "not_found"
    );
    assert_eq!(kind("terminal.get", json!({}))?, "invalid_params");
    assert_eq!(
        kind("terminal.attach", json!({"terminal": 5}))?,
        "invalid_params"
    );
    assert_eq!(
        kind("terminal.run", json!({"on": "moon"}))?,
        "machine_unknown"
    );
    assert_eq!(
        kind("terminal.run", json!({"argv": "sh"}))?,
        "invalid_params"
    );
    let set = json!({"name": "herdr-app", "value": {}, "version": 0});
    assert_eq!(kind("doc.set", set)?, "conflict");
    let put = json!({"terminal": "t1", "name": "a.png", "data": "not base64"});
    assert_eq!(kind("terminal.put", put)?, "invalid_params");
    assert_eq!(kind("server.stop", json!({}))?, "unknown_method");
    assert_eq!(
        kind("terminal.attach", json!({"terminal": "t2"}))?,
        "finished"
    );
    assert_eq!(
        kind("terminal.kill", json!({"terminal": "t2"}))?,
        "finished"
    );
    Ok(())
}

#[test]
fn an_attached_pane_answers_a_permission() -> Outcome {
    let mut herd = DemoHerd::new(0);
    let (mut peer, _) = Peer::connect(&mut herd)?;
    let events = peer.ok(&mut herd, "events.subscribe", json!({}))?;
    let events = u32::try_from(events["channel"].as_u64().ok_or("no channel")?)?;
    let pane = peer.attach(&mut herd, "t1", (90, 30), false)?;
    assert_ne!(pane, events);
    let mut screen = Screen::new(90, 30);
    screen.feed(&peer.stream(pane))?;
    assert!(screen.contains("❯ 1. Yes"));
    peer.events(events)?;

    peer.send(&mut herd, pane, DATA, b"1")?;
    screen.feed(&peer.stream(pane))?;
    assert!(!screen.contains("❯ 1. Yes"));
    let changes = peer.events(events)?;
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0]["method"], "event");
    assert_eq!(changes[0]["params"]["type"], "status");
    assert_eq!(changes[0]["params"]["terminal"], "t1");
    assert_eq!(changes[0]["params"]["data"]["status"]["state"], "working");

    herd.advance(5_000);
    peer.pump(&mut herd)?;
    screen.feed(&peer.stream(pane))?;
    assert!(screen.contains("12 passed"));
    let changes = peer.events(events)?;
    let of = |kind: &str| {
        let mine = |e: &&Value| e["params"]["type"] == kind && e["params"]["terminal"] == "t1";
        changes.iter().filter(mine).collect::<Vec<_>>()
    };
    assert_eq!(of("turn")[0]["params"]["data"]["turn"], 3);
    let status = of("status");
    let last = status.last().ok_or("no status")?;
    assert_eq!(last["params"]["data"]["status"]["state"], "done");
    assert!(last["params"]["seq"].as_u64() < of("turn")[0]["params"]["seq"].as_u64());
    let mut seqs: Vec<_> = changes
        .iter()
        .filter_map(|e| e["params"]["seq"].as_u64())
        .collect();
    let sorted = seqs.clone();
    seqs.sort();
    seqs.dedup();
    assert_eq!(seqs, sorted, "each event has its own, rising number");
    Ok(())
}

#[test]
fn watching_never_resizes_or_types() -> Outcome {
    let mut herd = DemoHerd::new(0);
    let (mut peer, _) = Peer::connect(&mut herd)?;
    let pane = peer.attach(&mut herd, "t3", (90, 30), false)?;
    let watch = peer.attach(&mut herd, "t3", (20, 5), true)?;
    peer.send(&mut herd, watch, RESIZE, &[20, 0, 5, 0])?;
    peer.send(&mut herd, watch, DATA, ESC)?;
    let record = herd.terminal("t3")?;
    assert_eq!((record.cols, record.rows), (90, 30));
    assert_eq!(record.status.as_ref().and_then(|s| s.progress), Some(40));
    peer.send(&mut herd, pane, RESIZE, &[100, 0, 40, 0])?;
    let record = peer.ok(&mut herd, "terminal.get", json!({"terminal": "t3"}))?;
    assert_eq!(
        (&record["cols"], &record["rows"]),
        (&json!(100), &json!(40))
    );
    // No size given: the terminal keeps its own.
    peer.attach(&mut herd, "t3", (0, 0), false)?;
    assert_eq!(herd.terminal("t3")?.cols, 100);
    peer.send(&mut herd, pane, RESIZE, &[1])?;
    peer.send(&mut herd, pane, RESIZE, &[0, 0, 0, 0])?;
    assert_eq!(herd.terminal("t3")?.cols, 100);
    Ok(())
}

#[test]
fn a_pane_that_reads_nothing_stays_within_credit_and_catches_up() -> Outcome {
    let mut herd = DemoHerd::new(0);
    let (mut peer, _) = Peer::connect(&mut herd)?;
    let pane = peer.attach(&mut herd, "t2", (80, 24), false)?;
    let mut screen = Screen::new(80, 24);
    screen.feed(&peer.stream(pane))?;
    peer.reads = false;
    let mut waiting = Vec::new();
    for n in 0..4_000 {
        herd.input("t2", format!("echo {n} {}\r", "z".repeat(200)).as_bytes())?;
        if n % 10 == 0 {
            // `pump` fails when the core sends past its credit.
            peer.pump(&mut herd)?;
            waiting.extend(peer.stream(pane));
        }
    }
    assert!(waiting.len() <= WINDOW);
    // Another call is answered while the pane is full.
    peer.ok(&mut herd, "terminal.list", json!({"all": false}))?;
    peer.reads = true;
    peer.credit(&mut herd, pane, waiting.len())?;
    peer.pump(&mut herd)?;
    screen.feed(&waiting)?;
    screen.feed(&peer.stream(pane))?;
    assert!(screen.contains("echo 3999 "));
    Ok(())
}

#[test]
fn a_subscriber_that_missed_events_gets_every_terminal_again() -> Outcome {
    let mut herd = DemoHerd::new(0);
    let (mut peer, _) = Peer::connect(&mut herd)?;
    let result = peer.ok(&mut herd, "events.subscribe", json!({}))?;
    let channel = u32::try_from(result["channel"].as_u64().ok_or("no channel")?)?;
    assert_eq!(result["terminals"].as_array().map(Vec::len), Some(9));
    let mut version = 0;
    for n in 0..5_000 {
        version = herd.set_document("notes", json!(n), version)?;
    }
    peer.pump(&mut herd)?;
    let events = peer.events(channel)?;
    assert_eq!(events[0]["method"], "missed");
    assert_eq!(events[0]["params"]["seq"], herd.seq());
    assert_eq!(
        events[0]["params"]["terminals"].as_array().map(Vec::len),
        Some(9)
    );
    herd.set_document("notes", json!(1), version)?;
    peer.pump(&mut herd)?;
    let events = peer.events(channel)?;
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["params"]["type"], "doc");
    assert_eq!(events[0]["params"]["data"]["name"], "notes");
    assert_eq!(events[0]["params"]["data"]["version"], version + 1);
    Ok(())
}

#[test]
fn the_end_of_a_program_closes_its_channels() -> Outcome {
    let mut herd = DemoHerd::new(0);
    let (mut peer, _) = Peer::connect(&mut herd)?;
    let pane = peer.attach(&mut herd, "t2", (80, 24), false)?;
    peer.send(&mut herd, pane, DATA, b"exit\r")?;
    let reason: Value = serde_json::from_slice(&peer.closed(pane).ok_or("no close")?)?;
    assert_eq!(reason, json!({"reason": "exited", "exit_code": 0}));
    assert!(!peer.stream(pane).is_empty(), "the last output comes first");

    // Closing a view is answered with an empty reason; the program stays.
    let pane = peer.attach(&mut herd, "t1", (80, 24), false)?;
    peer.send(&mut herd, pane, CLOSE, b"")?;
    assert_eq!(peer.closed(pane), Some(Vec::new()));
    peer.stream(pane);
    peer.send(&mut herd, pane, DATA, b"1")?;
    assert!(peer.stream(pane).is_empty());
    assert!(herd.terminal("t1")?.live());
    Ok(())
}

#[test]
fn compose_sends_photo_text_and_return() -> Outcome {
    let mut herd = DemoHerd::new(0);
    let (mut peer, _) = Peer::connect(&mut herd)?;
    let put = json!({"terminal": "lab/t1", "name": "paste.png", "data": "+/8="});
    let put = peer.ok(&mut herd, "terminal.put", put)?;
    assert_eq!(put["bytes"], 2);
    let path = put["path"].as_str().ok_or("no path")?.to_owned();
    let pane = peer.attach(&mut herd, "lab/t1", (80, 24), false)?;
    peer.send(
        &mut herd,
        pane,
        DATA,
        &paste(&format!("ここを直して {path}")),
    )?;
    let mut screen = Screen::new(80, 24);
    screen.feed(&peer.stream(pane))?;
    assert!(screen.contains("❯ ここを直して [Image #1]"));
    peer.send(&mut herd, pane, DATA, ENTER)?;
    herd.advance(20_000);
    peer.pump(&mut herd)?;
    screen.feed(&peer.stream(pane))?;
    assert!(screen.contains("「ここを直して [Image #1]」"));
    Ok(())
}

#[test]
fn a_space_can_be_made_split_and_closed_over_the_wire() -> Outcome {
    let mut herd = DemoHerd::new(0);
    let (mut peer, _) = Peer::connect(&mut herd)?;
    let labels = json!({"herdr.space": "sp9", "herdr.tab": "tb9", "herdr.seen": "0"});
    let run = json!({"keep": true, "labels": labels, "cwd": "/home/demo/new"});
    let made = peer.ok(&mut herd, "terminal.run", run)?;
    assert_eq!(made["address"], "t4");
    assert_eq!(made["labels"], labels);
    assert_eq!(made["cwd"], "/home/demo/new");
    let doc = peer.ok(&mut herd, "doc.get", json!({"name": "herdr-app"}))?;
    let mut value = doc["value"].clone();
    let spaces = value["spaces"].as_array_mut().ok_or("no spaces")?;
    spaces.push(json!({"id": "sp9", "name": "", "folder": "/home/demo/new", "tabs": []}));
    let set = json!({"name": "herdr-app", "value": value, "version": doc["version"]});
    let set = peer.ok(&mut herd, "doc.set", set)?;
    assert_eq!(set["version"], 2);
    let again = peer.ok(&mut herd, "doc.get", json!({"name": "herdr-app"}))?;
    assert_eq!(again["value"], value);
    let ended = peer.ok(&mut herd, "terminal.kill", json!({"terminal": "t4"}))?;
    assert_eq!(ended["state"], "finished");
    assert_eq!(
        peer.ok(&mut herd, "doc.get", json!({"name": "x"}))?["version"],
        0
    );
    Ok(())
}

#[test]
fn a_subscriber_hears_of_new_labelled_and_ended_terminals() -> Outcome {
    let mut herd = DemoHerd::new(0);
    let (mut peer, _) = Peer::connect(&mut herd)?;
    let events = peer.ok(&mut herd, "events.subscribe", json!({}))?;
    let events = u32::try_from(events["channel"].as_u64().ok_or("no channel")?)?;
    let run = json!({"argv": ["codex"], "on": "lab"});
    let made = peer.ok(&mut herd, "terminal.run", run)?;
    let seen = json!({"terminal": "lab/t7", "labels": {"herdr.seen": "0"}});
    peer.ok(&mut herd, "terminal.label", seen)?;
    peer.ok(&mut herd, "terminal.kill", json!({"terminal": "lab/t7"}))?;
    let heard = peer.events(events)?;
    let kinds: Vec<_> = heard.iter().map(|e| &e["params"]["type"]).collect();
    assert_eq!(kinds, ["created", "labels", "finished"]);
    assert!(heard.iter().all(|e| e["params"]["terminal"] == "lab/t7"));
    assert_eq!(heard[0]["params"]["data"], made);
    let labels = &heard[1]["params"]["data"];
    assert_eq!(labels["labels"], json!({"herdr.seen": "0"}));
    assert_eq!(labels["record"]["address"], "lab/t7");
    assert_eq!(heard[2]["params"]["data"]["reason"], "killed");
    Ok(())
}

#[test]
fn two_connections_share_one_herd() -> Outcome {
    let mut herd = DemoHerd::new(0);
    let (mut one, _) = Peer::connect(&mut herd)?;
    let (mut two, _) = Peer::connect(&mut herd)?;
    let pane = one.attach(&mut herd, "t1", (80, 24), false)?;
    let watch = two.attach(&mut herd, "t1", (80, 24), true)?;
    one.send(&mut herd, pane, DATA, ESC)?;
    two.pump(&mut herd)?;
    let mut screen = Screen::new(80, 24);
    screen.feed(&two.stream(watch))?;
    assert_eq!(demo::DOCUMENT, "herdr-app");
    assert!(!screen.contains("❯ 1. Yes"));
    Ok(())
}

#[test]
fn broken_requests_and_floods_are_bounded() -> Outcome {
    let mut herd = DemoHerd::new(0);
    let (mut peer, _) = Peer::connect(&mut herd)?;
    peer.send(&mut herd, 0, DATA, b"{not json")?;
    peer.send(&mut herd, 0, DATA, "[".repeat(100_000).as_bytes())?;
    peer.send(&mut herd, 0, DATA, br#"{"method":"terminal.list"}"#)?;
    peer.send(&mut herd, 77, DATA, b"nobody")?;
    peer.send(&mut herd, 0, CLOSE, b"")?;
    let list = peer.ok(&mut herd, "terminal.list", json!({"all": true}))?;
    assert_eq!(list["terminals"].as_array().map(Vec::len), Some(9));
    // Views are limited, and a client that never reads is let go.
    let mut views = 0;
    while peer.attach(&mut herd, "t1", (80, 24), true).is_ok() {
        views += 1;
        assert!(views < 1_000);
    }
    let get = json!({"id": 1, "method": "doc.get", "params": {"name": "herdr-app"}}).to_string();
    let flood = encode(0, DATA, get.as_bytes()).repeat(100);
    let ended = (0..300).any(|_| peer.session.feed(&mut herd, &flood).is_err());
    assert!(ended, "output without a reader is bounded");
    Ok(())
}

#[test]
fn a_call_that_cannot_be_answered_does_nothing() -> Outcome {
    let mut herd = DemoHerd::new(0);
    let (mut peer, _) = Peer::connect(&mut herd)?;
    let attach = json!({"terminal": "t1", "cols": 90, "rows": 30});
    for _ in 0..200 {
        let call = json!({"method": "terminal.attach", "params": attach}).to_string();
        peer.send(&mut herd, 0, DATA, call.as_bytes())?;
    }
    let kill = json!({"id": "x", "method": "terminal.kill", "params": {"terminal": "t1"}});
    peer.send(&mut herd, 0, DATA, kill.to_string().as_bytes())?;
    assert!(herd.terminal("t1")?.live(), "refused, and not done either");
    assert_eq!(herd.terminal("t1")?.cols, 80);
    peer.attach(&mut herd, "t1", (90, 30), false)?;
    Ok(())
}
