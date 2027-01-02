//! One recorder and its files: what a line may hold, and what is done with
//! lines that find no room.
use super::{
    line::{Device, End, Head, KEYS, Keyboard, Kind, Line, Touch, When},
    *,
};
use crate::measure::reading::{directory, lines, only_own_words};
use serde_json::Value;
use std::time::{Duration, Instant};

fn head() -> Head {
    Head {
        begin: 1_000_000,
        pressed: true,
        new: true,
        device: Some(Device {
            width: 1376,
            height: 1032,
            keyboard: Keyboard::Software,
        }),
        front: true,
    }
}

/// One of each.
fn every_line() -> Vec<Line> {
    let when = When::After(1_000_020);
    vec![
        Line::Asks { agent: 1, when },
        Line::Asks {
            agent: 2,
            when: When::Before,
        },
        Line::Question {
            agent: 1,
            kind: Kind::Allow,
            same: 2,
        },
        Line::Question {
            agent: 1,
            kind: Kind::Choose,
            same: 0,
        },
        Line::Question {
            agent: 1,
            kind: Kind::Write,
            same: 0,
        },
        Line::Question {
            agent: 1,
            kind: Kind::Unknown,
            same: 0,
        },
        Line::Touch {
            touch: Touch::Tap,
            x: 1,
            y: 2,
            on: places::DOCK_ANSWER,
            agent: Some(1),
        },
        Line::Touch {
            touch: Touch::Scroll,
            x: 1,
            y: 2,
            on: places::ELSEWHERE,
            agent: None,
        },
        Line::Keys {
            count: 99,
            to: Some((1, 1_000_090)),
        },
        Line::Keys { count: 2, to: None },
        Line::Sent { agent: 1 },
        Line::Shows { agent: None },
        Line::Screen { new: false },
        Line::Device(Device {
            width: 1,
            height: 2,
            keyboard: Keyboard::Hidden,
        }),
        Line::Front { front: false },
        Line::Stops {
            agent: 1,
            when: When::At,
            end: End::On,
        },
        Line::Stops {
            agent: 2,
            when,
            end: End::Gone,
        },
        Line::Stops {
            agent: 1,
            when,
            end: End::Away,
        },
        Line::Asks {
            agent: 1,
            when: When::Back,
        },
    ]
}

#[test]
fn a_file_holds_numbers_and_words_of_this_program_alone() {
    let root = directory("measure-words");
    let recorder = Recorder::default();
    recorder.write_to(root.clone());
    recorder.write(1, Line::Sent { agent: 1 });
    assert!(!recorder.is_on());
    recorder.begin(head()).unwrap_or_else(|e| panic!("{e}"));
    for (n, line) in every_line().into_iter().enumerate() {
        recorder.write(1_000_050 + n as Ms, line);
    }
    recorder.end();
    let lines = lines(&root);
    assert_eq!(lines.len(), every_line().len() + 2, "{lines:?}");
    lines.iter().for_each(only_own_words);
    assert_eq!(lines[0]["e"], "begin");
    assert_eq!(lines[0]["at"], 1_000_000);
    assert_eq!(lines[1]["t"], 50);
    assert_eq!(lines[1]["after"], 20);
    assert_eq!(lines[2]["after"], Value::Null);
    let keys = lines.iter().find(|line| line["e"] == "key");
    let keys = keys.unwrap_or_else(|| panic!("no keys"));
    assert_eq!(keys["n"], KEYS, "no more is told");
    assert_eq!(keys["until"], 90);
}

#[test]
fn every_name_of_a_control_is_one_and_hides_what_it_stands_for() {
    use crate::qa_ax::ids;
    assert_eq!(places::plain(ids::KEY_BAND_CTRL), places::KEYS);
    assert_eq!(
        places::plain(ids::SIDEBAR_HOST_QA_ALPHA),
        places::SIDEBAR_HOST
    );
    assert_eq!(places::plain(ids::SETTINGS_CLOSE), "settings.close");
    let all = include_str!("../qa_ax_ids.rs");
    for id in all.split('"').filter(|word| word.starts_with("qa.")) {
        let id: &'static str = Box::leak(id.to_owned().into_boxed_str());
        let told = places::plain(id);
        for host in ["qa-alpha", "qa-beta", "forward-qa", "entry-", "ctrl"] {
            assert!(
                !told.contains(host) || id.starts_with("qa.p"),
                "{id}: {told}"
            );
        }
    }
}

/// What the queue has no room for is counted, and nobody waits for it.
#[test]
fn lines_without_room_are_counted() {
    let root = directory("measure-lost");
    let recorder = Recorder::default();
    recorder.write_to(root.clone());
    recorder.begin(head()).unwrap_or_else(|e| panic!("{e}"));
    let begun = Instant::now();
    let given = 20_000;
    for _ in 0..given {
        recorder.write(1_000_001, Line::Sent { agent: 1 });
    }
    assert!(
        begun.elapsed() < Duration::from_secs(2),
        "{:?}",
        begun.elapsed()
    );
    // The end needs room too.
    std::thread::sleep(Duration::from_millis(300));
    recorder.write(1_000_001, Line::Shows { agent: None });
    recorder.end();
    let lines = lines(&root);
    let sent = lines.iter().filter(|line| line["e"] == "sent").count();
    let lost = lines.iter().filter(|line| line["e"] == "lost");
    let lost: u64 = lost.filter_map(|line| line["n"].as_u64()).sum();
    assert_eq!(sent as u64 + lost, given);
}

#[test]
fn without_a_folder_nothing_begins() {
    let recorder = Recorder::default();
    assert!(matches!(
        recorder.begin(head()),
        Err(crate::Error::MeasureFolder)
    ));
    assert!(!recorder.is_on());
}
