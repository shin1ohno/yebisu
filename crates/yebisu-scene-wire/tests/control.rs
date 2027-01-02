//! Control messages: their JSON, what is ignored and what is refused.

mod support;

use serde_json::{Value, json};
use support::{
    Outcome, messages,
    raw::{CONTROL, bytes, message},
};
use yebisu_scene_wire::{
    Button, ClientControl, ClientMessage, Error, FrameDecoder, GalleryAnswer, GalleryAsk,
    GalleryFacts, GalleryItem, GalleryKind, GalleryStep, GalleryStepState, GalleryTool,
    HostControl, MessageType, Mods, Phase, ResyncReason, Strikes, Update, Verdict, Viewport,
    limits::{MAX_BADGE_BYTES, MAX_CONTROL_MESSAGE, STRIKE_WINDOW},
};

fn from_client(text: &str) -> Result<ClientControl, Error> {
    let bytes = message(CONTROL, bytes().put(text.as_bytes()));
    let mut stream = bytes.as_slice();
    let message = yebisu_scene_wire::read_message(&mut stream)?.ok_or(Error::Truncated)?;
    match ClientMessage::read(&message)? {
        ClientMessage::Control(control) => Ok(control),
        _ => Err(Error::Direction(0)),
    }
}

fn from_host(text: &str) -> Result<HostControl, Error> {
    let viewport = Viewport {
        width: 100,
        height: 80,
        scale: 2.0,
    };
    let bytes = message(CONTROL, bytes().put(text.as_bytes()));
    let mut stream = bytes.as_slice();
    let message = yebisu_scene_wire::read_message(&mut stream)?.ok_or(Error::Truncated)?;
    match FrameDecoder::new(viewport)?.apply(&message)? {
        Update::Control(control) => Ok(control),
        _ => Err(Error::Direction(0)),
    }
}

/// What the client writes, as JSON, and that the host reads the same.
fn client_json(control: ClientControl) -> Outcome<Value> {
    let read = messages(&ClientMessage::Control(control.clone()).to_bytes(4)?)?;
    let [message] = read.as_slice() else {
        return Err("not one message".into());
    };
    assert_eq!((message.kind, message.epoch), (MessageType::Control, 4));
    let again = ClientMessage::read(message)?;
    assert_eq!(again, ClientMessage::Control(control));
    Ok(serde_json::from_slice(&message.body)?)
}

fn host_json(control: HostControl) -> Outcome<Value> {
    let read = messages(&control.to_bytes(4)?)?;
    let [message] = read.as_slice() else {
        return Err("not one message".into());
    };
    let text = std::str::from_utf8(&message.body)?;
    assert_eq!(from_host(text)?, control);
    Ok(serde_json::from_slice(&message.body)?)
}

#[test]
fn the_json_of_the_client() -> Outcome {
    let press = ClientControl::Press {
        win: 1,
        x: 10.5,
        y: 20.0,
        button: Button::Left,
        clicks: 1,
        mods: Mods {
            cmd: true,
            function: true,
            ..Mods::default()
        },
    };
    let expected = json!({
        "t": "press", "win": 1, "x": 10.5, "y": 20.0, "button": "left", "clicks": 1,
        "mods": {"cmd": true, "fn": true},
    });
    assert_eq!(client_json(press)?, expected);
    let scroll = ClientControl::Scroll {
        win: 1,
        x: 1.0,
        y: 2.0,
        dx: 0.0,
        dy: -7.5,
        phase: Phase::Momentum,
        mods: Mods::default(),
    };
    let expected = json!({
        "t": "scroll", "win": 1, "x": 1.0, "y": 2.0, "dx": 0.0, "dy": -7.5, "phase": "momentum",
    });
    assert_eq!(client_json(scroll)?, expected);
    let install = ClientControl::Gallery {
        id: 9,
        ask: GalleryAsk::Install {
            key: "mods:a/b/".to_owned(),
        },
    };
    let expected = json!({"t": "gallery", "id": 9, "op": "install", "key": "mods:a/b/"});
    assert_eq!(client_json(install)?, expected);
    for control in [
        ClientControl::Hello {
            version: "0.1.1".to_owned(),
            width: 2388,
            height: 1668,
            scale: 2.0,
            dark: true,
            locale: "ja-JP".to_owned(),
            reduce_motion: true,
        },
        ClientControl::Resize {
            width: 1194,
            height: 1668,
            scale: 2.0,
        },
        ClientControl::Appearance {
            dark: false,
            reduce_motion: false,
        },
        ClientControl::Release {
            win: 1,
            x: 1.0,
            y: 1.0,
            button: Button::Right,
            clicks: 2,
            mods: Mods::default(),
        },
        ClientControl::Move {
            win: 1,
            x: 1.0,
            y: 1.0,
            button: Some(Button::Middle),
            mods: Mods::default(),
        },
        ClientControl::Leave { win: 1 },
        ClientControl::LongPress {
            win: 1,
            x: 0.0,
            y: 0.0,
        },
        ClientControl::KeyDown {
            win: 1,
            key: "a".to_owned(),
            text: Some("A".to_owned()),
            repeat: false,
            mods: Mods::default(),
        },
        ClientControl::KeyUp {
            win: 1,
            key: "escape".to_owned(),
            mods: Mods::default(),
        },
        ClientControl::Modifiers {
            win: 1,
            mods: Mods::default(),
        },
        ClientControl::Commit {
            win: 1,
            text: "漢字".to_owned(),
        },
        ClientControl::Marked { win: 1 },
        ClientControl::Unmark { win: 1 },
        ClientControl::Clipboard { id: 1, text: None },
        ClientControl::Visible { win: 1, on: false },
        ClientControl::Ping { n: 1 },
        ClientControl::Gallery {
            id: 1,
            ask: GalleryAsk::List {
                kind: Some(GalleryKind::Layout),
                query: "terminal".to_owned(),
                installed: false,
                offset: 0,
                limit: 50,
            },
        },
        ClientControl::Gallery {
            id: 1,
            ask: GalleryAsk::Approve {
                key: "mods:a/b/".to_owned(),
                hash: "0f".to_owned(),
            },
        },
        ClientControl::Gallery {
            id: 1,
            ask: GalleryAsk::Stop { key: None },
        },
        ClientControl::Gallery {
            id: 1,
            ask: GalleryAsk::Open {
                key: "mods:a/b/".to_owned(),
                way: 1,
            },
        },
    ] {
        client_json(control)?;
    }
    Ok(())
}

#[test]
fn the_json_of_the_host() -> Outcome {
    let item = GalleryItem {
        key: "layouts:a/b/".to_owned(),
        kind: GalleryKind::Layout,
        name: "B".to_owned(),
        author: "a".to_owned(),
        summary: String::new(),
        installed: true,
        ..GalleryItem::default()
    };
    let list = HostControl::Gallery {
        id: 9,
        answer: GalleryAnswer::List {
            total: 1,
            offset: 0,
            items: vec![item.clone()],
            stopped: false,
            stale: String::new(),
        },
    };
    let expected = json!({
        "t": "gallery", "id": 9, "op": "list", "total": 1, "offset": 0,
        "items": [{"key": "layouts:a/b/", "kind": "layout", "name": "B", "author": "a",
            "summary": "", "installed": true, "open": false}],
    });
    assert_eq!(host_json(list)?, expected);
    let text = "x".to_owned();
    let facts = Box::new(GalleryFacts {
        hash: "0f".to_owned(),
        runs: vec!["git".to_owned()],
        tools: vec![GalleryTool {
            name: "jq".to_owned(),
            command: "brew install jq".to_owned(),
            missing: true,
        }],
        steps: vec![GalleryStep {
            title: "Build x".to_owned(),
            command: "cargo install --path .".to_owned(),
            state: GalleryStepState::Failed,
            ..GalleryStep::default()
        }],
        yours: vec!["gh auth login".to_owned()],
        writes_files: true,
        ..GalleryFacts::default()
    });
    for control in [
        HostControl::Hello {
            version: text.clone(),
            herdr: text.clone(),
            wire: 1,
        },
        HostControl::Window {
            win: 1,
            title: text.clone(),
            main: true,
        },
        HostControl::Closed { win: 1 },
        HostControl::Cursor {
            style: text.clone(),
        },
        HostControl::ScrollEdge { win: 1 },
        HostControl::OpenUrl { url: text.clone() },
        HostControl::OpenFile {
            path: text.clone(),
            reveal: true,
        },
        HostControl::ClipboardWrite { text: text.clone() },
        HostControl::ClipboardRead { id: 1 },
        HostControl::Notify {
            tag: text.clone(),
            title: text.clone(),
            body: text.clone(),
        },
        HostControl::Badge { text: text.clone() },
        HostControl::Sound { name: text.clone() },
        HostControl::Pong { n: 1 },
        HostControl::Gallery {
            id: 1,
            answer: GalleryAnswer::Details {
                item: item.clone(),
                text: text.clone(),
                needs: vec![text.clone()],
                facts: facts.clone(),
            },
        },
        HostControl::Gallery {
            id: 1,
            answer: GalleryAnswer::Approval {
                item: item.clone(),
                statement: text.clone(),
                needs: Vec::new(),
                facts,
            },
        },
        HostControl::Gallery {
            id: 1,
            answer: GalleryAnswer::All { stopped: true },
        },
        HostControl::Gallery {
            id: 1,
            answer: GalleryAnswer::Progress { text: text.clone() },
        },
        HostControl::Gallery {
            id: 1,
            answer: GalleryAnswer::Done {
                item,
                ways: vec![text.clone()],
                notes: Vec::new(),
            },
        },
        HostControl::Gallery {
            id: 1,
            answer: GalleryAnswer::Failed { text: text.clone() },
        },
        HostControl::Error { text },
    ] {
        host_json(control)?;
    }
    Ok(())
}

#[test]
fn unknown_messages_and_fields_are_ignored() -> Outcome {
    assert_eq!(
        from_client(r#"{"t":"wiggle","win":1,"how":[1,{"much":2}]}"#)?,
        ClientControl::Unknown
    );
    assert_eq!(from_host(r#"{"t":"wiggle"}"#)?, HostControl::Unknown);
    let gallery = from_client(r#"{"t":"gallery","id":3,"op":"rate","stars":5}"#)?;
    let expected = ClientControl::Gallery {
        id: 3,
        ask: GalleryAsk::Unknown,
    };
    assert_eq!(gallery, expected);
    let leave = from_client(r#"{"t":"leave","win":2,"new":true}"#)?;
    assert_eq!(leave, ClientControl::Leave { win: 2 });
    // Left out: the left button, one click, no modifiers.
    let press = from_client(r#"{"t":"press","win":2,"x":1,"y":2}"#)?;
    assert!(matches!(
        press,
        ClientControl::Press {
            button: Button::Left,
            clicks: 1,
            ..
        }
    ));
    Ok(())
}

/// What an older host or client leaves out has a harmless meaning.
#[test]
fn gallery_messages_may_leave_out_what_came_later() -> Outcome {
    let open = from_client(r#"{"t":"gallery","id":3,"op":"open","key":"k"}"#)?;
    let expected = GalleryAsk::Open {
        key: "k".to_owned(),
        way: 0,
    };
    assert_eq!(
        open,
        ClientControl::Gallery {
            id: 3,
            ask: expected
        }
    );
    let item = r#"{"key":"k","kind":"mod","name":"n"}"#;
    let details = from_host(&format!(
        r#"{{"t":"gallery","id":3,"op":"details","item":{item},"text":"","needs":[]}}"#
    ))?;
    let HostControl::Gallery {
        answer: GalleryAnswer::Details { item, facts, .. },
        ..
    } = details
    else {
        return Err("not the details".into());
    };
    assert!(!facts.approved && facts.hash.is_empty());
    assert!(!item.installed && !item.stopped);
    let rows = vec!["\"x\""; 257].join(",");
    let long = format!(
        r#"{{"t":"gallery","id":3,"op":"done","item":{{"key":"k","kind":"mod","name":"n"}},"ways":[{rows}]}}"#
    );
    assert!(matches!(from_host(&long), Err(Error::Limit { .. })));
    Ok(())
}

#[test]
fn broken_control_messages_are_refused() {
    for text in [
        "",
        "[]",
        "{}",
        r#"{"t":1}"#,
        r#"{"t":"leave"}"#,
        r#"{"t":"leave","win":-1}"#,
        r#"{"t":"leave","win":1} "#.repeat(2).as_str(),
        r#"{"t":"press","win":1,"x":1e39,"y":0}"#,
        r#"{"t":"press","win":1,"x":70000,"y":0}"#,
        r#"{"t":"press","win":1,"x":0,"y":null}"#,
        r#"{"t":"press","win":1,"x":0,"y":0,"clicks":0}"#,
        r#"{"t":"press","win":1,"x":0,"y":0,"button":"fourth"}"#,
        r#"{"t":"scroll","win":1,"x":0,"y":0,"dx":0,"dy":-1e30,"phase":"moved"}"#,
        r#"{"t":"resize","width":0,"height":5,"scale":2}"#,
        r#"{"t":"resize","width":5,"height":8193,"scale":2}"#,
        r#"{"t":"resize","width":5,"height":5,"scale":0.1}"#,
        r#"{"t":"resize","width":5,"height":5,"scale":9}"#,
        r#"{"t":"gallery","id":1,"op":"list","limit":201}"#,
        r#"{"t":"gallery","id":1,"op":"list","limit":2,"kind":"theme"}"#,
    ] {
        let error = from_client(text).err();
        assert!(
            error.as_ref().is_some_and(|error| !error.is_fatal()),
            "{text}: {error:?}"
        );
    }
    let items = vec![r#"{"key":"k","kind":"mod","name":"n"}"#; 201].join(",");
    let page =
        format!(r#"{{"t":"gallery","id":1,"op":"list","total":1,"offset":0,"items":[{items}]}}"#);
    assert!(matches!(from_host(&page), Err(Error::Limit { .. })));
}

/// Both sides hold the badge to one short line; an empty one clears it.
#[test]
fn a_badge_is_short() -> Outcome {
    let badge = |bytes: usize| HostControl::Badge {
        text: "9".repeat(bytes),
    };
    assert_eq!(host_json(badge(2))?, json!({"t": "badge", "text": "99"}));
    assert_eq!(host_json(badge(0))?, json!({"t": "badge", "text": ""}));
    host_json(badge(MAX_BADGE_BYTES))?;
    let long = badge(MAX_BADGE_BYTES + 1);
    assert!(matches!(
        long.to_bytes(1),
        Err(Error::Limit {
            what: "badge bytes",
            ..
        })
    ));
    let long = serde_json::to_string(&long)?;
    assert!(matches!(from_host(&long), Err(Error::Limit { .. })));
    assert!(from_host(r#"{"t":"badge"}"#).is_err());
    assert!(from_host(r#"{"t":"badge","text":3}"#).is_err());
    Ok(())
}

#[test]
fn a_control_message_has_at_most_64_kib() -> Outcome {
    let commit = |bytes: usize| {
        ClientMessage::Control(ClientControl::Commit {
            win: 1,
            text: "a".repeat(bytes),
        })
    };
    let frame = r#"{"t":"commit","win":1,"text":""}"#.len();
    let most = commit(MAX_CONTROL_MESSAGE - frame).to_bytes(1)?;
    assert_eq!(messages(&most)?.len(), 1);
    let above = commit(MAX_CONTROL_MESSAGE - frame + 1).to_bytes(1);
    assert!(matches!(above, Err(Error::Limit { .. })));
    Ok(())
}

#[test]
fn acknowledgements_and_restarts() -> Outcome {
    for sent in [
        ClientMessage::Ack(77),
        ClientMessage::Resync(ResyncReason::BadMessage),
        ClientMessage::Resync(ResyncReason::LostState),
    ] {
        let read = messages(&sent.to_bytes(6)?)?;
        let message = read.first().ok_or("message")?;
        assert_eq!(message.epoch, 6);
        assert_eq!(ClientMessage::read(message)?, sent);
    }
    for (kind, body) in [
        (17, vec![1, 0, 0]),
        (17, vec![1, 0, 0, 0, 0]),
        (18, vec![3]),
        (18, vec![1, 1]),
        (4, vec![]),
    ] {
        let read = messages(&message(kind, bytes().put(&body)))?;
        assert!(ClientMessage::read(read.first().ok_or("message")?).is_err());
    }
    Ok(())
}

#[test]
fn three_strikes_in_a_minute_close_the_link() {
    let start = std::time::Instant::now();
    let mut strikes = Strikes::default();
    assert_eq!(strikes.add(start), Verdict::Resync);
    assert_eq!(strikes.add(start + STRIKE_WINDOW / 2), Verdict::Resync);
    // The first is a minute old by now.
    assert_eq!(strikes.add(start + STRIKE_WINDOW), Verdict::Resync);
    assert_eq!(strikes.add(start + STRIKE_WINDOW), Verdict::Close);
}

#[test]
fn verify_says_beforehand_what_sending_refuses() -> Outcome {
    let moved = |x| ClientControl::Move {
        win: 1,
        x,
        y: 0.0,
        button: None,
        mods: Mods::default(),
    };
    let commit = |bytes: usize| ClientControl::Commit {
        win: 1,
        text: "a".repeat(bytes),
    };
    // `{"t":"commit","win":1,"text":""}` is 32 bytes.
    let fits = [moved(65_536.0), commit(MAX_CONTROL_MESSAGE - 32)];
    let refused = [
        moved(65_537.0),
        moved(f32::NAN),
        commit(MAX_CONTROL_MESSAGE - 31),
    ];
    for control in fits {
        control.verify()?;
        ClientMessage::Control(control).to_bytes(1)?;
    }
    for control in refused {
        assert!(control.verify().is_err());
        assert!(ClientMessage::Control(control).to_bytes(1).is_err());
    }
    Ok(())
}

#[test]
fn a_decoder_for_a_later_link_starts_at_a_later_epoch() -> Outcome {
    let viewport = Viewport {
        width: 100,
        height: 80,
        scale: 2.0,
    };
    let mut decoder = FrameDecoder::starting_at(7, viewport)?;
    assert_eq!(decoder.epoch(), 7);
    assert_eq!(decoder.begin(viewport)?, 8);
    // What an earlier link sent is ignored, not refused.
    let old = support::raw::envelope(1, support::raw::TILE, 0, 6, &[1, 2, 3]);
    for message in messages(&old)? {
        assert_eq!(decoder.apply(&message)?, Update::None);
    }
    assert!(FrameDecoder::starting_at(0, viewport).is_err());
    Ok(())
}

/// A host without steps and one with more kinds of them than this client knows.
#[test]
fn steps_of_other_hosts_are_read() -> Result<(), Box<dyn std::error::Error>> {
    let old: GalleryFacts = serde_json::from_value(json!({"hash": "0f", "tools": []}))?;
    assert!(old.steps.is_empty() && old.yours.is_empty() && old.left_out.is_empty());
    let new = json!({"steps": [{"title": "Build x", "state": "paused", "more": 1}]});
    let new: GalleryFacts = serde_json::from_value(new)?;
    assert_eq!(new.steps.len(), 1);
    assert_eq!(
        new.steps.first().map(|step| step.state),
        Some(GalleryStepState::Unknown)
    );
    Ok(())
}
