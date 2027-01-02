//! What is on the disk before an answer goes out, and what the next start
//! finds.
use super::*;
use crate::ask::ledger::Boot;
use std::time::Instant;

fn folder(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("yebisu-journal-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    path
}

fn drawn(slot: u8) -> Drawn {
    Drawn {
        host: "me@pro-dev".into(),
        boot: Boot {
            core: "c0ffee".into(),
            link: 0,
        },
        slot,
        version: 3,
        id: "1".repeat(32),
        digest: "a".repeat(64),
    }
}

fn mark(number: u8) -> String {
    format!("{number:032x}")
}

fn loaded(root: &Path) -> Loaded {
    let journal = Journal::start(Some(root.to_owned()));
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(loaded) = journal.take_loaded() {
            return loaded;
        }
        assert!(Instant::now() < deadline, "never loaded");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn lines(root: &Path) -> Vec<Value> {
    read_lines(&root.join(FILE))
}

#[test]
fn an_answer_is_on_the_disk_when_the_commit_returns() {
    let root = folder("commit");
    let journal = Journal::start(Some(root.clone()));
    assert!(journal.commit(answer(&mark(1), &drawn(7), "allow", 77)));
    let line = &lines(&root)[0];
    assert_eq!((&line["slot"], &line["version"]), (&json!(7), &json!(3)));
    assert_eq!(
        (&line["choice"], &line["answer_id"]),
        (&json!("allow"), &json!(mark(1)))
    );
    // A folder that cannot be made is no record.
    let broken = Journal::start(Some(root.join(FILE)));
    assert!(!broken.commit(answer(&mark(2), &drawn(8), "allow", 77)));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn the_next_start_finds_the_answers_without_an_end() {
    let root = folder("restart");
    {
        let journal = Journal::start(Some(root.clone()));
        for number in 1..=3 {
            assert!(journal.commit(answer(&mark(number), &drawn(number), "stop", 77)));
        }
        journal.record(outcome(&mark(1), State::Received, None, false, 78));
        journal.record(json!({"kind": "card", "repeat": "npm", "at_ms": 79}));
        assert!(journal.commit(outcome(&mark(3), State::Changed, None, false, 80)));
    }
    // A line that was cut by a crash does not hide the others.
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(root.join(FILE))
        .unwrap_or_else(|e| panic!("{e}"));
    file.write_all(b"{\"kind\":\"answ")
        .unwrap_or_else(|e| panic!("{e}"));
    let loaded = loaded(&root);
    let open = |number: u8, received| Unfinished {
        answer_id: mark(number),
        drawn: drawn(number),
        choice: "stop".into(),
        received,
    };
    // A receipt is no end, and it asks for no fence.
    assert_eq!(loaded.unfinished, [open(2, false), open(1, true)]);
    assert_eq!(loaded.own.len(), 3);
    assert_eq!(loaded.repeats, [("npm".to_owned(), 79)]);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_full_file_makes_room_and_keeps_the_open_answers() {
    let root = folder("bounded");
    let mut file = File::open(root.clone());
    let add = |file: &mut File, line: &Value| {
        file.append(line, false).unwrap_or_else(|e| panic!("{e}"));
    };
    add(&mut file, &answer(&mark(1), &drawn(1), "allow", 1));
    let filler = json!({"kind": "open", "x": "x".repeat(1000)});
    for _ in 0..2500 {
        add(&mut file, &filler);
    }
    for name in [FILE, OLD_FILE] {
        let size = std::fs::metadata(root.join(name)).map_or(0, |file| file.len());
        assert!((1..=MAX_FILE + 2000).contains(&size), "{name}: {size}");
    }
    assert_eq!(lines(&root)[0]["answer_id"], mark(1));
    assert_eq!(loaded(&root).unfinished.len(), 1);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_full_queue_is_told_in_the_next_line() {
    let (sender, queue) = sync_channel(1);
    let journal = Journal {
        lines: Some(sender),
        ..Journal::default()
    };
    for number in 0..3 {
        journal.record(json!({"n": number}));
    }
    let next = || match queue.try_recv() {
        Ok(Order::Line(line)) => line,
        _ => Value::Null,
    };
    assert_eq!(next()["n"], 0);
    journal.record(json!({"n": 3}));
    let line = next();
    assert_eq!(
        (&line["n"], &line["dropped_before"]),
        (&json!(3), &json!(2))
    );
}
