use super::*;

fn ok<T>(result: Result<T>) -> T {
    result.unwrap_or_else(|error| panic!("{error}"))
}

fn uid(byte: u8) -> TerminalUid {
    TerminalUid([byte; 16])
}

#[test]
fn messages_survive_every_split_of_the_stream() {
    let asks = [
        Ask::Hello { version: VERSION },
        Ask::Report {
            from: Moment(1),
            to: Moment(2),
        },
        Ask::List { after: None },
        Ask::List { after: Some(9) },
        Ask::Get {
            name: FileName::Segment {
                uid: uid(7),
                index: 3,
            },
            offset: 1 << 40,
            len: MAX_GET,
        },
        Ask::Control {
            action: Action::Forget,
            uid: uid(8),
        },
    ];
    let mut stream = Vec::new();
    for message in &asks {
        stream.extend(ok(ask(message)));
    }
    stream.extend(ok(frame(Kind::Data, &[])));
    for step in 1..stream.len() {
        let mut frames = Frames::default();
        let mut read = Vec::new();
        let mut data = 0;
        for piece in stream.chunks(step) {
            frames.push(piece);
            while let Some((kind, payload)) = ok(frames.next_frame()) {
                match kind {
                    Kind::Ask => read.push(ok(read_ask(&payload))),
                    Kind::Data => data += 1,
                    Kind::Tell => panic!("nobody told anything"),
                }
            }
        }
        assert_eq!((read.as_slice(), data, frames.pending()), (&asks[..], 1, 0));
    }
}

#[test]
fn answers_round_trip() {
    let info = FileInfo {
        name: FileName::Index { id: 12 },
        len: 5,
        sha256: std::array::from_fn(|at| at as u8 * 7),
        from: Moment(3),
        to: Moment(4),
    };
    let tells = [
        Tell::Hello {
            version: VERSION,
            host: HostId([1; 16]),
            name: "mini".into(),
            recorder: "0.1.1".into(),
            now: Moment(5),
            health: Health {
                recording: true,
                ..Health::default()
            },
        },
        Tell::Report(serde_json::json!({"rows": []})),
        Tell::Changes {
            changes: vec![
                Change::Added(info),
                Change::Gone(FileName::Index { id: 11 }),
                Change::Forgotten(uid(9)),
            ],
            next: 44,
            more: true,
            reset: false,
            named: Vec::new(),
        },
        Tell::Controlled {
            uid: uid(2),
            action: Action::Pause,
        },
        Tell::Refused {
            why: Refusal::NotFound,
        },
    ];
    for message in tells {
        let mut frames = Frames::default();
        frames.push(&ok(tell(&message)));
        let Some((Kind::Tell, payload)) = ok(frames.next_frame()) else {
            panic!("no answer");
        };
        assert_eq!(ok(read_tell(&payload)), message);
    }
}

/// The names came later than the messages: an iPad from before reads the list without
/// them, and an older host's list has none.
#[test]
fn names_in_a_list_are_for_those_who_know_them() {
    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "snake_case")]
    enum Before {
        Changes {
            changes: Vec<Change>,
            next: u64,
            more: bool,
            reset: bool,
        },
    }
    let called = Called {
        uid: uid(3),
        origin: Origin::ClaudeRecord,
        name: "夜の記録".to_owned(),
        address: "a1b2".to_owned(),
        program: "claude".to_owned(),
        cwd: "/work".to_owned(),
        from: Moment(5),
        to: Moment(9),
    };
    let told = Tell::Changes {
        changes: vec![Change::Forgotten(uid(1))],
        next: 7,
        more: false,
        reset: false,
        named: vec![called],
    };
    let json = serde_json::to_string(&told).unwrap_or_else(|e| panic!("{e}"));
    let Before::Changes {
        changes,
        next,
        more,
        reset,
    } = serde_json::from_str(&json).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!((changes.len(), next, more, reset), (1, 7, false, false));
    assert_eq!(ok(read_tell(json.as_bytes())), told);
    let old = r#"{"changes":{"changes":[],"next":7,"more":false,"reset":false}}"#;
    let Tell::Changes { named, .. } = ok(read_tell(old.as_bytes())) else {
        panic!("another answer");
    };
    assert!(named.is_empty());
    let short = format!(r#"{{"uid":{}}}"#, serde_json::json!(uid(3)));
    let short: Called = serde_json::from_str(&short).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!((short.uid, short.origin), (uid(3), Origin::Core));
}

#[test]
fn a_hostile_length_or_kind_is_refused_before_memory_is_used() {
    let mut frames = Frames::default();
    frames.push(&u32::MAX.to_le_bytes());
    assert!(matches!(frames.next_frame(), Err(Error::TooLarge { .. })));
    for bad in [&[0, 0, 0, 0][..], &[1, 0, 0, 0, 9]] {
        let mut frames = Frames::default();
        frames.push(bad);
        assert!(
            matches!(frames.next_frame(), Err(Error::Invalid(_))),
            "{bad:?}"
        );
    }
    assert!(frame(Kind::Data, &vec![0; MAX_FRAME]).is_err());
    assert!(read_ask(b"{\"forget_everything\":{}}").is_err());
}
