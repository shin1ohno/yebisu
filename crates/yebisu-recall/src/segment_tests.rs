use super::*;
use crate::{
    codec::Writer,
    model::{Foreground, MAX_PAYLOAD, Record, Status},
};

fn ok<T>(result: Result<T>) -> T {
    result.unwrap_or_else(|error| panic!("{error}"))
}

fn keyframe(text: &str) -> Event {
    Event::Paint {
        reason: PaintReason::Keyframe,
        bytes: text.as_bytes().to_vec(),
    }
}

fn output(text: &str) -> Event {
    Event::Output(text.as_bytes().to_vec())
}

const FIRST: Cursor = Cursor {
    at: Moment(1_000),
    seq: 40,
};

fn started() -> Builder {
    let mut builder = Builder::new(
        TerminalUid([1; 16]),
        HostId([2; 16]),
        3,
        FIRST,
        Some([0xab; 32]),
        "r1+t1",
    );
    ok(builder.push(Moment(1_000), &Event::Record(Box::default())));
    ok(builder.push(Moment(1_000), &Event::Size { cols: 80, rows: 24 }));
    ok(builder.push_key(Moment(1_001), &keyframe("\x1bc$ ")));
    builder
}

/// Three keyframes at 1001, 1200 and 1200, with output in between.
fn sample() -> Builder {
    let mut builder = started();
    ok(builder.push(Moment(1_050), &output("ls\r\n")));
    ok(builder.push(Moment(1_100), &Event::Title("計画".into())));
    ok(builder.push_key(Moment(1_200), &keyframe("\x1bc$ ls")));
    ok(builder.push(Moment(1_200), &output("日本語\r\n")));
    ok(builder.push(Moment(1_200), &keyframe("\x1bc日本語")));
    ok(builder.push(Moment(1_300), &Event::Turn(1)));
    builder.note_masked(2);
    builder
}

fn all(entries: Entries<'_>) -> Vec<Decoded> {
    entries.map(ok).collect()
}

/// A file with this head and this body, whatever they say.
fn forged(head: &serde_json::Value, body: &[u8]) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    out.number(u64::from(VERSION));
    out.bytes(head.to_string().as_bytes());
    out.extend(zstd::bulk::compress(body, 3).unwrap_or_else(|error| panic!("{error}")));
    out
}

fn head_json(builder: &Builder) -> serde_json::Value {
    let (head, _) = ok(read_head(&ok(builder.finish(1))));
    serde_json::to_value(head).unwrap_or_else(|error| panic!("{error}"))
}

fn body_of(builder: &Builder) -> Vec<u8> {
    ok(Segment::decode(&ok(builder.finish(1)))).body
}

#[test]
fn a_segment_comes_back_as_it_was_built() {
    let builder = sample();
    let file = ok(builder.finish(LEVEL));
    let segment = ok(Segment::decode(&file));
    let head = segment.head();
    assert_eq!((head.index, head.first), (3, FIRST));
    assert_eq!(head.last, builder.cursor());
    assert_eq!((head.last.at, head.last.seq), (Moment(1_300), 49));
    assert_eq!(head.previous, Some([0xab; 32]));
    assert_eq!((head.rules.as_str(), head.masked), ("r1+t1", 2));
    // "ls", its line end, three wide characters and theirs; no keyframes.
    assert_eq!(head.raw_bytes, 4 + 9 + 2);
    assert_eq!(segment.body.len(), builder.len());

    let entries = all(segment.entries());
    let numbers: Vec<u64> = entries.iter().map(|entry| entry.seq).collect();
    assert_eq!(numbers, (40..49).collect::<Vec<_>>());
    assert_eq!(entries[4].event, Some(Event::Title("計画".into())));
    assert_eq!(entries[4].at, Moment(1_100));
}

#[test]
fn replay_starts_at_any_key() {
    let segment = ok(Segment::decode(&ok(sample().finish(1))));
    let entries = all(segment.entries());
    let keys: Vec<(u64, u64)> = segment
        .head()
        .keys
        .iter()
        .map(|key| (key.at.0, key.seq))
        .collect();
    assert_eq!(keys, [(1_001, 42), (1_200, 45), (1_200, 47)]);
    for (number, key) in segment.head().keys.iter().enumerate() {
        let from = all(segment.entries_from(number));
        let skipped = (key.seq - 40) as usize;
        assert_eq!(from, entries[skipped..], "key {number}");
        assert_eq!((from[0].at, from[0].seq), (key.at, key.seq));
    }
    let before = [0, 1_000, 1_001, 1_199, 1_200, 9_999].map(|at| segment.key_before(Moment(at)));
    assert_eq!(before, [0, 0, 0, 0, 2, 2]);
    let mut none = segment.entries_from(3);
    assert!(matches!(none.next(), Some(Err(Error::Invalid(_)))));
    assert!(none.next().is_none());
}

#[test]
fn debug_output_has_no_terminal_content() {
    let mut builder = started();
    ok(builder.push(Moment(1_001), &output("AAAA")));
    let segment = ok(Segment::decode(&ok(builder.finish(1))));
    for text in [format!("{builder:?}"), format!("{segment:?}")] {
        // "A" is 65 in a printed byte vector.
        assert!(text.contains("raw_bytes: 4") && !text.contains("65, 65"));
    }
}

#[test]
fn the_head_reads_alone() {
    let file = ok(sample().finish(1));
    let (head, body) = ok(read_head(&file));
    assert_eq!(head, *ok(Segment::decode(&file)).head());
    assert_eq!(ok(read_head(&file[..body])).0, head);
    for cut in 0..body {
        assert!(read_head(&file[..cut]).is_err(), "{cut}");
    }
}

#[test]
fn segments_follow_each_other_without_a_hole() {
    let before = sample();
    let file = ok(before.finish(1));
    let mut after = Builder::new(
        TerminalUid([1; 16]),
        HostId([2; 16]),
        4,
        before.cursor(),
        Some(digest(&file)),
        "r1+t1",
    );
    assert_eq!(
        ok(after.push(Moment(900), &Event::Record(Box::default()))),
        49
    );
    // The clock went back; the recording does not.
    assert_eq!(after.cursor().at, Moment(1_300));
    let mut other = file.clone();
    other[9] ^= 1;
    assert_ne!(digest(&other), digest(&file));
}

#[test]
fn an_unfinished_segment_can_be_shown_and_continued() {
    let mut builder = sample();
    assert_eq!(
        all(ok(Segment::decode(&ok(builder.finish(1)))).entries()).len(),
        9
    );
    ok(builder.push(Moment(2_000), &output("more")));
    assert_eq!(
        all(ok(Segment::decode(&ok(builder.finish(1)))).entries()).len(),
        10
    );
}

#[test]
fn a_segment_starts_with_record_size_and_keyframe() {
    let empty = || {
        Builder::new(
            TerminalUid([1; 16]),
            HostId([2; 16]),
            0,
            Cursor::default(),
            None,
            "r1",
        )
    };
    let record = Event::Record(Box::default());
    let size = Event::Size { cols: 80, rows: 24 };
    assert!(empty().push(Moment(1), &output("x")).is_err());
    let mut builder = empty();
    assert!(builder.is_empty() && builder.finish(1).is_err());
    ok(builder.push(Moment(1), &record));
    assert!(builder.push(Moment(1), &keyframe("x")).is_err());
    ok(builder.push(Moment(1), &size));
    let attached = Event::Paint {
        reason: PaintReason::Attached,
        bytes: Vec::new(),
    };
    assert!(builder.push(Moment(1), &attached).is_err());
    assert!(builder.push_key(Moment(1), &attached).is_err());
    assert!(builder.finish(1).is_err());
    ok(builder.push_key(Moment(1), &keyframe("")));
    ok(builder.push(Moment(1), &attached));
    ok(Segment::decode(&ok(builder.finish(1))));
}

#[test]
fn a_refused_event_changes_nothing() {
    let mut builder = started();
    let before = (builder.cursor(), builder.len(), builder.raw_bytes());
    let huge = Event::Output(vec![0; MAX_PAYLOAD + 1]);
    assert!(matches!(
        builder.push(Moment(5_000), &huge),
        Err(Error::TooLarge { .. })
    ));
    let large = Event::Output(vec![0; MAX_PAYLOAD]);
    for _ in 0..3 {
        ok(builder.push(Moment(1_001), &large));
    }
    let full = (builder.cursor(), builder.len(), builder.raw_bytes());
    assert_eq!(full.2, before.2 + 3 * MAX_PAYLOAD as u64);
    assert!(matches!(
        builder.push(Moment(5_000), &large),
        Err(Error::TooLarge {
            what: "segment body",
            ..
        })
    ));
    assert_eq!((builder.cursor(), builder.len(), builder.raw_bytes()), full);
}

#[test]
fn there_are_only_so_many_keys() {
    let mut builder = started();
    for _ in 1..MAX_KEYS {
        ok(builder.push_key(Moment(1_001), &keyframe("k")));
    }
    assert!(builder.push_key(Moment(1_001), &keyframe("k")).is_err());
    let segment = ok(Segment::decode(&ok(builder.finish(1))));
    assert_eq!(segment.head().keys.len(), MAX_KEYS);
}

/// A segment whose record, status and foreground program are far too large.
#[test]
fn facts_of_any_size_do_not_cost_the_segment() {
    let long = "x".repeat(MAX_TEXT);
    let escaped = "\u{1}".repeat(MAX_TEXT);
    let mut builder = Builder::new(
        TerminalUid([1; 16]),
        HostId([2; 16]),
        0,
        Cursor::default(),
        None,
        "r1",
    );
    let record = Record {
        address: "t2".into(),
        argv: vec![long.clone(); 18],
        labels: [(escaped.clone(), escaped.clone())].into(),
        cwd: escaped.clone(),
        ..Record::default()
    };
    ok(builder.push(Moment(1), &Event::Record(Box::new(record))));
    ok(builder.push(Moment(1), &Event::Size { cols: 80, rows: 24 }));
    ok(builder.push_key(Moment(1), &keyframe("$ ")));
    ok(builder.push(Moment(2), &output("before")));
    let foreground = Foreground {
        name: "claude".into(),
        argv: vec![long; 18],
        cwd: String::new(),
    };
    ok(builder.push(Moment(3), &Event::Foreground(Some(Box::new(foreground)))));
    let status = Status {
        state: "working".into(),
        msg: escaped.clone(),
        title: escaped.clone(),
        app: escaped,
        ..Status::default()
    };
    ok(builder.push(Moment(4), &Event::Status(Some(Box::new(status)))));
    ok(builder.push(Moment(5), &output("after")));
    let entries = all(ok(Segment::decode(&ok(builder.finish(1)))).entries());
    assert_eq!(entries.len(), 7);
    let Some(Event::Record(record)) = &entries[0].event else {
        panic!("no record");
    };
    assert_eq!(record.address, "t2");
    assert!(record.argv.last().is_some_and(|last| last.starts_with('…')));
    let Some(Event::Foreground(Some(program))) = &entries[4].event else {
        panic!("no foreground program");
    };
    assert_eq!(program.name, "claude");
    let Some(Event::Status(Some(status))) = &entries[5].event else {
        panic!("no status");
    };
    assert!(status.state == "working" && status.msg.ends_with('…'));
    assert_eq!(entries[6].event, Some(output("after")));
}

/// A redraw is found again however long ago it was drawn: the window is the
/// whole segment. zstd's own for this level is 2 MiB.
#[test]
fn the_window_is_the_whole_segment() {
    let screen = inflate::tests::noise(3 << 20, 11);
    let mut builder = started();
    for _ in 0..2 {
        ok(builder.push(Moment(1_001), &Event::Output(screen.clone())));
    }
    let file = ok(builder.finish(LEVEL));
    assert!(file.len() < screen.len() + screen.len() / 8);
    ok(Segment::decode(&file));
}

#[test]
fn a_later_versions_head_field_is_ignored_and_its_file_is_refused() {
    let builder = sample();
    let mut head = head_json(&builder);
    head["weather"] = "雨".into();
    assert_eq!(
        ok(Segment::decode(&forged(&head, &body_of(&builder))))
            .head()
            .masked,
        2
    );
    let mut file = ok(builder.finish(1));
    file[4] = 2;
    assert!(matches!(
        Segment::decode(&file),
        Err(Error::Version { version: 2, .. })
    ));
}

#[test]
fn a_later_versions_event_keeps_its_place() {
    let builder = sample();
    let mut body = body_of(&builder);
    let mut head = head_json(&builder);
    body.push(200);
    body.number(5);
    body.bytes(b"from the future");
    head["last"] = serde_json::json!({ "at": 1_305, "seq": 50 });
    let segment = ok(Segment::decode(&forged(&head, &body)));
    let last = all(segment.entries()).pop();
    assert_eq!(last.map(|entry| (entry.seq, entry.event)), Some((49, None)));
}

#[test]
fn a_head_that_disagrees_with_its_body_is_refused() {
    let builder = sample();
    let body = body_of(&builder);
    let good = head_json(&builder);
    ok(Segment::decode(&forged(&good, &body)));
    let wrong = |change: &dyn Fn(&mut serde_json::Value)| {
        let mut head = good.clone();
        change(&mut head);
        assert!(Segment::decode(&forged(&head, &body)).is_err(), "{head}");
    };
    wrong(&|head| head["last"]["seq"] = 50.into());
    wrong(&|head| head["last"]["at"] = 1_301.into());
    wrong(&|head| head["first"]["seq"] = 39.into());
    wrong(&|head| head["first"]["at"] = 1_001.into());
    wrong(&|head| head["first"]["at"] = u64::MAX.into());
    wrong(&|head| head["keys"] = serde_json::json!([]));
    wrong(&|head| head["keys"][1]["offset"] = 99.into());
    wrong(&|head| head["keys"][1]["at"] = 1_199.into());
    wrong(&|head| head["keys"][2]["seq"] = 46.into());
    wrong(&|head| head["keys"][2]["offset"] = u64::MAX.into());
    wrong(&|head| head["previous"] = "ab".into());
    wrong(&|head| head["previous"] = "é".repeat(32).into());
    // What the terminal sent, claimed to be nothing, less or more.
    for bytes in [0, 14, 16, u64::MAX] {
        wrong(&|head| head["raw_bytes"] = bytes.into());
    }
    // A keyframe that is not listed: the first one, one between, the last.
    for hidden in 0..3 {
        wrong(&|head| {
            let keys = head["keys"].as_array_mut();
            keys.map(|keys| keys.remove(hidden));
        });
    }
    // One more key, behind the last keyframe: it points at the entry of a turn,
    // which is four bytes long.
    let turn = body.len() as u64 - 4;
    wrong(&|head| {
        let key = serde_json::json!({ "offset": turn, "at": 1_300, "seq": 48 });
        if let Some(keys) = head["keys"].as_array_mut() {
            keys.push(key);
        }
    });
    // A key that points at an entry which is not a keyframe.
    let (_, output) = body.split_at(good["keys"][0]["offset"].as_u64().unwrap_or(0) as usize);
    let step = output.len() as u64;
    wrong(&|head| head["keys"][1]["offset"] = step.into());
}

/// The entries of a file nobody's builder would write, with the head that
/// describes them.
fn forged_from(events: &[Event]) -> Vec<u8> {
    let mut head = head_json(&started());
    let mut body = Vec::new();
    let mut cursor = FIRST;
    let mut keys = Vec::new();
    let mut raw_bytes = 0;
    for event in events {
        let offset = body.len() as u64;
        let seq = ok(cursor.write(Moment(1_001), event, &mut body));
        match event {
            event if is_keyframe(event) => keys.push(KeyPoint {
                offset,
                at: cursor.at,
                seq,
            }),
            Event::Output(bytes) | Event::Paint { bytes, .. } => raw_bytes += bytes.len(),
            _ => {}
        }
    }
    head["keys"] = serde_json::json!(keys);
    head["last"] = serde_json::json!({ "at": cursor.at, "seq": cursor.seq });
    head["raw_bytes"] = raw_bytes.into();
    forged(&head, &body)
}

#[test]
fn a_file_that_starts_with_anything_else_is_refused() {
    let record = || Event::Record(Box::default());
    let size = || Event::Size { cols: 80, rows: 24 };
    let key = || keyframe("$ ");
    let attached = Event::Paint {
        reason: PaintReason::Attached,
        bytes: b"$ ".to_vec(),
    };
    ok(Segment::decode(&forged_from(&[record(), size(), key()])));
    for start in [
        // The keyframe stands in its place, and what is before it is wrong.
        [output("x"), size(), key()],
        [size(), record(), key()],
        [record(), output("x"), key()],
        [record(), record(), key()],
        [key(), size(), key()],
        [record(), key(), key()],
        [record(), size(), attached],
    ] {
        let mut events = start.to_vec();
        events.extend([key(), output("more")]);
        let file = forged_from(&events);
        assert!(Segment::decode(&file).is_err(), "{start:?}");
    }
    // The same with a head that calls the third entry the first key.
    let file = forged_from(&[output("x"), output("y"), key()]);
    ok(read_head(&file));
    assert!(matches!(
        Segment::decode(&file),
        Err(Error::Invalid("segment start"))
    ));
}

/// A device reads heads without their bodies, so what is wrong with a head
/// alone has to show without one.
#[test]
fn a_head_that_contradicts_itself_is_refused_without_its_body() {
    let good = head_json(&sample());
    let read = |head: &serde_json::Value| read_head(&forged(head, b""));
    ok(read(&good));
    let wrong = |change: &dyn Fn(&mut serde_json::Value)| {
        let mut head = good.clone();
        change(&mut head);
        assert!(
            matches!(read(&head), Err(Error::Invalid("segment keys"))),
            "{head}"
        );
    };
    // The keys are entries 42, 45 and 47 of 40..49, at 1001, 1200 and 1200 of
    // 1000..=1300.
    wrong(&|head| head["keys"][1]["offset"] = 0.into());
    wrong(&|head| head["keys"][1]["offset"] = head["keys"][0]["offset"].clone());
    wrong(&|head| head["keys"][1]["seq"] = 42.into());
    wrong(&|head| head["keys"][1]["seq"] = 47.into());
    wrong(&|head| head["keys"][1]["at"] = 1_000.into());
    wrong(&|head| head["keys"][1]["at"] = 1_201.into());
    wrong(&|head| head["keys"][0]["seq"] = 41.into());
    wrong(&|head| head["keys"][2]["seq"] = 49.into());
    wrong(&|head| head["keys"][2]["at"] = 1_301.into());
    wrong(&|head| head["first"]["at"] = 1_002.into());
    wrong(&|head| head["first"]["seq"] = u64::MAX.into());
    wrong(&|head| head["last"]["at"] = 1_199.into());
    wrong(&|head| head["last"]["seq"] = 47.into());
    // Equal moments and the numbers next to the ends are right.
    for (part, at) in [("first", 1_001), ("last", 1_200)] {
        let mut head = good.clone();
        head[part]["at"] = at.into();
        ok(read(&head));
    }
    let mut head = good.clone();
    head["last"]["seq"] = 48.into();
    ok(read(&head));
}

#[test]
fn a_head_with_too_much_in_it_is_refused_without_its_body() {
    let good = head_json(&sample());
    let with = |count: usize, rules: usize| {
        let mut head = good.clone();
        let keys: Vec<KeyPoint> = (0..count as u64)
            .map(|at| KeyPoint {
                offset: at,
                at: Moment(1_001),
                seq: 42 + at,
            })
            .collect();
        head["keys"] = serde_json::json!(keys);
        head["last"]["seq"] = 1_000_000.into();
        head["rules"] = "r".repeat(rules).into();
        read_head(&forged(&head, b"")).map(|_| ())
    };
    ok(with(MAX_KEYS, MAX_TEXT));
    assert!(matches!(
        with(MAX_KEYS + 1, 1),
        Err(Error::TooLarge {
            what: "segment keys",
            got: 4097,
            ..
        })
    ));
    assert!(matches!(
        with(1, MAX_TEXT + 1),
        Err(Error::TooLarge {
            what: "mask rules",
            ..
        })
    ));
}

#[test]
fn damaged_files_are_errors_and_never_panics() {
    let file = ok(sample().finish(6));
    for cut in 0..file.len() {
        assert!(Segment::decode(&file[..cut]).is_err(), "{cut}");
    }
    for at in 0..file.len() {
        for bit in 0..8 {
            let mut damaged = file.clone();
            damaged[at] ^= 1 << bit;
            if let Ok(segment) = Segment::decode(&damaged) {
                // Text may differ; the structure holds.
                assert!(segment.entries().count() >= 3);
            }
        }
    }
}
