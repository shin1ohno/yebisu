//! The demo core's limits on one connection, and answers a client acts on.
mod demo_support;

use demo_support::{
    ENTER, Outcome, paste,
    peer::{CREDIT, DATA, Peer, RESIZE, WINDOW, encode},
};
use serde_json::{Value, json};
use yebisu_parity::demo::DemoHerd;

#[test]
fn a_connection_that_ended_sends_nothing_more() -> Outcome {
    let mut herd = DemoHerd::new(0);
    let (mut peer, _) = Peer::connect(&mut herd)?;
    let list = json!({"id": 1, "method": "terminal.list"}).to_string();
    let broken = [encode(0, DATA, list.as_bytes()), encode(1, 9, b"")].concat();
    assert!(peer.session.feed(&mut herd, &broken).is_err());
    peer.session.pump(&herd);
    assert!(peer.session.take(usize::MAX).is_empty());
    Ok(())
}

#[test]
fn a_size_with_a_side_of_zero_is_none() -> Outcome {
    let mut herd = DemoHerd::new(0);
    let (mut peer, _) = Peer::connect(&mut herd)?;
    let pane = peer.attach(&mut herd, "t3", (90, 30), false)?;
    for size in [[50, 0, 0, 0], [0, 0, 50, 0]] {
        peer.send(&mut herd, pane, RESIZE, &size)?;
        let record = herd.terminal("t3")?;
        assert_eq!((record.cols, record.rows), (90, 30));
    }
    Ok(())
}

#[test]
fn a_closed_view_makes_room_for_another() -> Outcome {
    let mut herd = DemoHerd::new(0);
    let (mut peer, _) = Peer::connect(&mut herd)?;
    let mut views = Vec::new();
    while let Ok(view) = peer.attach(&mut herd, "t1", (80, 24), true) {
        views.push(view);
        assert!(views.len() <= 64);
    }
    assert_eq!(views.len(), 64);
    let attach = json!({"terminal": "t1", "observe": true});
    let kind = peer.refused(&mut herd, "terminal.attach", attach)?;
    assert_eq!(kind, "unavailable");
    let last = views.pop().ok_or("no view")?;
    peer.send(&mut herd, last, demo_support::peer::CLOSE, b"")?;
    let new = peer.attach(&mut herd, "t1", (80, 24), true)?;
    assert!(new > last, "a number is never used twice");
    Ok(())
}

#[test]
fn a_full_store_is_not_an_ended_terminal() -> Outcome {
    let mut herd = DemoHerd::new(0);
    let (mut peer, _) = Peer::connect(&mut herd)?;
    let photo = json!({"terminal": "t2", "name": "a.png", "data": "AAAA"});
    for _ in 0..64 {
        let put = peer.ok(&mut herd, "terminal.put", photo.clone())?;
        assert_eq!(put["bytes"], 3);
    }
    // The app says "terminal ended" for the kind `finished`.
    let kind = peer.refused(&mut herd, "terminal.put", photo)?;
    assert_eq!(kind, "unavailable");
    Ok(())
}

#[test]
fn only_whole_base64_is_a_file() -> Outcome {
    let mut herd = DemoHerd::new(0);
    let (mut peer, _) = Peer::connect(&mut herd)?;
    for (data, bytes) in [("", 0), ("AA==", 1), ("AAA=", 2), ("+/09", 3)] {
        let put = json!({"terminal": "t2", "name": "a", "data": data});
        assert_eq!(peer.ok(&mut herd, "terminal.put", put)?["bytes"], bytes);
    }
    for data in ["A===", "====", "AAA", "AA=A", "AA\n=", "-_-_"] {
        let put = json!({"terminal": "t2", "name": "a", "data": data});
        let kind = peer.refused(&mut herd, "terminal.put", put)?;
        assert_eq!(kind, "invalid_params", "{data:?}");
    }
    Ok(())
}

#[test]
fn a_subscriber_hears_of_each_new_title() -> Outcome {
    let mut herd = DemoHerd::new(0);
    let (mut peer, _) = Peer::connect(&mut herd)?;
    let events = peer.ok(&mut herd, "events.subscribe", json!({}))?;
    let events = u32::try_from(events["channel"].as_u64().ok_or("no channel")?)?;
    let pane = peer.attach(&mut herd, "lab/t1", (80, 24), false)?;
    peer.send(&mut herd, pane, DATA, &paste("新しい仕事"))?;
    peer.send(&mut herd, pane, DATA, ENTER)?;
    peer.send(&mut herd, pane, DATA, b"/exit\r")?;
    let heard = peer.events(events)?;
    let titles: Vec<&Value> = heard
        .iter()
        .filter(|event| event["params"]["type"] == "title")
        .map(|event| &event["params"]["data"]["title"])
        .collect();
    assert_eq!(titles, [&json!("新しい仕事"), &Value::Null]);
    Ok(())
}

#[test]
fn credit_nobody_had_to_give_is_not_saved_up() -> Outcome {
    let mut herd = DemoHerd::new(0);
    let (mut peer, _) = Peer::connect(&mut herd)?;
    let pane = peer.attach(&mut herd, "t2", (80, 24), false)?;
    peer.stream(pane);
    peer.reads = false;
    for _ in 0..8 {
        let more = u32::MAX.to_le_bytes();
        peer.session.feed(&mut herd, &encode(pane, CREDIT, &more))?;
    }
    let mut sent = 0;
    for n in 0..4_000 {
        herd.input("t2", format!("echo {n} {}\r", "z".repeat(200)).as_bytes())?;
        if n % 10 == 0 {
            // `pump` fails when more than one window is on its way.
            peer.pump(&mut herd)?;
            sent += peer.stream(pane).len();
        }
    }
    assert_eq!(sent, WINDOW);
    Ok(())
}

#[test]
fn an_ended_terminal_has_no_process_and_is_not_hidden_when_listed() -> Outcome {
    let mut herd = DemoHerd::new(0);
    let (mut peer, _) = Peer::connect(&mut herd)?;
    let ended = peer.ok(&mut herd, "terminal.kill", json!({"terminal": "t2"}))?;
    assert_eq!(ended["pid"], Value::Null);
    assert_eq!(ended["foreground"], Value::Null);
    let list = peer.ok(&mut herd, "terminal.list", json!({"all": true}))?;
    assert_eq!(list["hidden_finished"], 0);
    Ok(())
}

#[test]
fn a_new_terminal_is_kept_when_the_client_says_so() -> Outcome {
    let mut herd = DemoHerd::new(0);
    let (mut peer, _) = Peer::connect(&mut herd)?;
    for keep in [true, false] {
        let made = peer.ok(&mut herd, "terminal.run", json!({"keep": keep}))?;
        assert_eq!(made["keep"], keep);
    }
    Ok(())
}
