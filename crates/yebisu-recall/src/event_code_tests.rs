use super::*;
use crate::model::{Foreground, MAX_ITEMS, Record, Status};

fn ok<T>(result: Result<T>) -> T {
    result.unwrap_or_else(|error| panic!("{error}"))
}

fn every_event() -> Vec<Event> {
    let mut events = vec![
        Event::Record(Box::new(Record {
            session: "default".into(),
            address: "t7".into(),
            argv: vec!["claude".into(), "--resume".into()],
            labels: [("task".to_owned(), "夜の作業".to_owned())].into(),
            cols: 120,
            rows: 40,
            ..Record::default()
        })),
        Event::Output("テスト\x1b[31m成功\x1b[0m\r\n".as_bytes().to_vec()),
        Event::Output(vec![0xff, 0x00]),
        Event::Size {
            cols: 200,
            rows: 50,
        },
        Event::Title("計画".into()),
        Event::Status(None),
        Event::Status(Some(Box::new(Status {
            state: "blocked".into(),
            kind: Some("permission".into()),
            ..Status::default()
        }))),
        Event::Turn(42),
        Event::Foreground(None),
        Event::Foreground(Some(Box::new(Foreground {
            name: "cargo".into(),
            ..Foreground::default()
        }))),
        Event::Paused,
        Event::Resumed,
        Event::Ended {
            code: Some(-1),
            signal: Some(9),
            reason: "killed".into(),
        },
        Event::Ended {
            code: None,
            signal: None,
            reason: String::new(),
        },
        Event::Clock(Moment(5)),
        Event::Compared {
            rows: 40,
            differed: 0,
        },
    ];
    events.extend(PAINTS.map(|reason| Event::Paint {
        reason,
        bytes: b"\x1bcscreen".to_vec(),
    }));
    events.extend(CAUSES.map(|cause| {
        Event::Gap(Gap {
            cause,
            from: Moment(10),
            to: Moment(20),
            lines: (cause != GapCause::HostDown).then_some(3),
        })
    }));
    events
}

#[test]
fn every_event_round_trips_with_its_number_and_moment() {
    let mut bytes = Vec::new();
    let mut writer = Cursor {
        at: Moment(1_000),
        seq: 7,
    };
    let start = writer;
    let events = every_event();
    for (step, event) in (0..).zip(&events) {
        assert_eq!(
            ok(writer.write(Moment(1_000 + step * 3), event, &mut bytes)),
            7 + step
        );
    }
    let mut reader = Reader::new(&bytes);
    let mut cursor = start;
    for (step, event) in (0..).zip(events) {
        let entry = ok(cursor.read(&mut reader));
        assert_eq!(
            entry.known(),
            Some(Entry {
                at: Moment(1_000 + step * 3),
                seq: 7 + step,
                event
            })
        );
    }
    assert!(reader.is_empty());
    assert_eq!(cursor, writer);
}

#[test]
fn moments_never_step_back() {
    let mut bytes = Vec::new();
    let mut writer = Cursor {
        at: Moment(500),
        seq: 0,
    };
    ok(writer.write(Moment(400), &Event::Paused, &mut bytes));
    let entry = ok(Cursor {
        at: Moment(500),
        seq: 0,
    }
    .read(&mut Reader::new(&bytes)));
    assert_eq!(entry.at, Moment(500));
}

#[test]
fn a_later_versions_event_is_skipped_and_still_counted() {
    let mut bytes = vec![200];
    bytes.number(4);
    bytes.bytes(b"from the future");
    let mut writer = Cursor {
        at: Moment(4),
        seq: 1,
    };
    ok(writer.write(Moment(9), &Event::Resumed, &mut bytes));
    let mut reader = Reader::new(&bytes);
    let mut cursor = Cursor::default();
    assert_eq!(ok(cursor.read(&mut reader)).event, None);
    let next = ok(cursor.read(&mut reader));
    assert_eq!(
        (next.seq, next.at, next.event),
        (1, Moment(9), Some(Event::Resumed))
    );
}

#[test]
fn damaged_bytes_are_errors_and_never_panics() {
    let mut bytes = Vec::new();
    let mut writer = Cursor::default();
    for event in every_event() {
        ok(writer.write(Moment(1), &event, &mut bytes));
    }
    for cut in 0..bytes.len() {
        let mut reader = Reader::new(&bytes[..cut]);
        let mut cursor = Cursor::default();
        while !reader.is_empty() && cursor.read(&mut reader).is_ok() {}
    }
    for at in 0..bytes.len() {
        for flip in [0x01, 0x80, 0xff] {
            let mut damaged = bytes.clone();
            damaged[at] ^= flip;
            let mut reader = Reader::new(&damaged);
            let mut cursor = Cursor::default();
            while !reader.is_empty() && cursor.read(&mut reader).is_ok() {}
        }
    }
}

/// What a source may put into a fact, at the limits: texts of 64 KiB, lists of
/// 4096 entries or of entries of 64 KiB, and characters that JSON makes longer.
fn facts_at_the_limits() -> Vec<Event> {
    let texts = |character: &str| {
        let text = character.repeat(MAX_TEXT / character.len());
        let argv = |(count, len): (usize, usize)| vec![text[..len].to_owned(); count];
        let labels = |(count, len): (usize, usize)| {
            (0..count)
                .map(|at| (format!("{at:04}{}", &text[4..len]), text[..len].to_owned()))
                .collect()
        };
        let (many, long) = ((MAX_ITEMS, 1 << 10), (20, MAX_TEXT));
        let record = |arguments, named| {
            Event::Record(Box::new(Record {
                session: text.clone(),
                core: text.clone(),
                address: text.clone(),
                name: Some(text.clone()),
                cwd: text.clone(),
                parent: Some(text.clone()),
                argv: argv(arguments),
                labels: labels(named),
                ..Record::default()
            }))
        };
        vec![
            record((0, 0), (0, 0)),
            record((3, MAX_TEXT), (0, 0)),
            record(long, (1, MAX_TEXT)),
            record((1, MAX_TEXT), long),
            record(many, many),
            Event::Foreground(Some(Box::new(Foreground {
                name: text.clone(),
                argv: argv(long),
                cwd: text.clone(),
            }))),
            Event::Status(Some(Box::new(Status {
                app: text.clone(),
                state: text.clone(),
                kind: Some(text.clone()),
                msg: text.clone(),
                progress: Some(100),
                title: text.clone(),
            }))),
            Event::Title(text.clone()),
            Event::Ended {
                code: Some(i32::MIN),
                signal: Some(i32::MAX),
                reason: text.clone(),
            },
        ]
    };
    ["x", "\u{1}", "\""].into_iter().flat_map(texts).collect()
}

#[test]
fn what_is_written_without_an_error_reads_again() {
    let mut events = facts_at_the_limits();
    events.extend([
        Event::Output(vec![0xff; MAX_PAYLOAD]),
        Event::Paint {
            reason: PaintReason::Keyframe,
            bytes: vec![0xff; MAX_PAYLOAD - 1],
        },
        Event::Turn(u64::MAX),
        Event::Clock(Moment(u64::MAX)),
        Event::Size {
            cols: u16::MAX,
            rows: u16::MAX,
        },
        Event::Gap(Gap {
            cause: GapCause::Unexplained,
            from: Moment(u64::MAX),
            to: Moment(0),
            lines: Some(u64::MAX),
        }),
    ]);
    for (number, event) in events.iter().enumerate() {
        let mut bytes = Vec::new();
        let mut writer = Cursor::default();
        ok(writer.write(Moment(u64::MAX), event, &mut bytes));
        let mut cursor = Cursor::default();
        let mut reader = Reader::new(&bytes);
        let read = cursor.read(&mut reader);
        let read = ok(read.map_err(|error| {
            panic!("event {number}: {error}");
        }));
        assert!(reader.is_empty());
        assert_eq!(cursor, writer);
        // What was read is written the same: `live` is copied into a segment.
        let mut again = Vec::new();
        let read = read.event.unwrap_or(Event::Paused);
        ok(Cursor::default().write(Moment(u64::MAX), &read, &mut again));
        assert!(again == bytes, "event {number}");
    }
}

#[test]
fn a_refused_event_leaves_no_trace() {
    let mut bytes = vec![1, 2, 3];
    let mut cursor = Cursor::default();
    for event in [
        Event::Output(vec![0; MAX_PAYLOAD + 1]),
        Event::Paint {
            reason: PaintReason::Redrawn,
            bytes: vec![0; MAX_PAYLOAD],
        },
    ] {
        assert!(cursor.write(Moment(9), &event, &mut bytes).is_err());
    }
    // No number is left for the entry after this one.
    let mut last = Cursor {
        at: Moment(1),
        seq: u64::MAX,
    };
    assert!(last.write(Moment(9), &Event::Paused, &mut bytes).is_err());
    assert_eq!((last.at, last.seq), (Moment(1), u64::MAX));
    assert_eq!((cursor, bytes), (Cursor::default(), vec![1, 2, 3]));
}

#[test]
fn skipping_and_reading_come_to_the_same_place() {
    let mut events = every_event();
    events.push(Event::Output(Vec::new()));
    let mut bytes = Vec::new();
    let mut writer = Cursor::default();
    for (step, event) in (0..).zip(&events) {
        ok(writer.write(Moment(step), event, &mut bytes));
    }
    let mut reader = Reader::new(&bytes);
    let mut cursor = Cursor::default();
    for event in &events {
        let (mut read, mut from) = (cursor, reader.clone());
        ok(read.read(&mut from));
        let skipped = ok(cursor.skip(&mut reader));
        let expected = match event {
            Event::Paint {
                reason: PaintReason::Keyframe,
                ..
            } => Skipped::Keyframe,
            Event::Output(bytes) | Event::Paint { bytes, .. } => Skipped::Sent(bytes.len()),
            _ => Skipped::Other,
        };
        assert_eq!(skipped, expected);
        assert_eq!((cursor, reader.remaining()), (read, from.remaining()));
    }
    assert_eq!(cursor, writer);
}

#[test]
fn a_long_title_is_cut_at_a_character() {
    let mut bytes = Vec::new();
    let title = "あ".repeat(MAX_TEXT);
    ok(Cursor::default().write(Moment(0), &Event::Title(title), &mut bytes));
    let Some(Event::Title(read)) = ok(Cursor::default().read(&mut Reader::new(&bytes))).event
    else {
        panic!("not a title");
    };
    assert!(read.len() <= MAX_TEXT && read.len() > MAX_TEXT - 3);
}
