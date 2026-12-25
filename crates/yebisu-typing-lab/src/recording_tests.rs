use super::*;
use crate::{keys, test_support::Tape};

#[test]
fn a_recording_survives_writing_and_reading() {
    let mut tape = Tape::new()
        .tty(0, false, true)
        .out(1, "\u{1b}[1m日本語\r\n")
        .key(2, "あ")
        .named(3, "ctrl+a")
        .event(4, ClientPaneInputEvent::Paste("a\nb".to_owned()), true)
        .0;
    tape.header.typist = Some("aalto:1".to_owned());
    tape.entries.push(Entry::Foreground {
        t: 5000,
        name: "bash".to_owned(),
    });
    tape.entries.push(Entry::Size {
        t: 5500,
        cols: 30,
        rows: 4,
    });
    tape.entries.push(Entry::Screen {
        t: 6000,
        sha256: "00".to_owned(),
        rows: vec!["$ 日本語".to_owned(), String::new()],
    });
    let text = tape.to_text().unwrap_or_else(|error| panic!("{error}"));
    let back = Recording::parse(&text, Path::new("x")).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(back, tape);
}

#[test]
fn the_documented_lines_can_be_read() {
    let text = r#"{"v":1,"name":"n","program":"p","cols":10,"rows":5}
["o",10,"aGk="]
["i",20,{"TextCommit":"x"},{"press":15}]
["t",20,{"echo":false,"canon":true}]
"#;
    let recording =
        Recording::parse(text, Path::new("x")).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(
        recording.entries[1],
        Entry::Input {
            t: 20,
            event: keys::text("x"),
            note: Note {
                press: 15,
                input: true,
                secret: false,
                step: 0
            }
        }
    );
    let Entry::Tty { tty, .. } = recording.entries[2] else {
        panic!("no flags");
    };
    assert!(tty.is_password_prompt());
}

#[test]
fn a_damaged_recording_names_the_line() {
    let head = r#"{"v":1,"name":"n","program":"p","cols":10,"rows":5}"#;
    for (rest, line) in [
        ("[\"o\",10,\"***\"]", 2),
        ("[\"o\",10,\"aGk=\"]\n[\"o\",9,\"aGk=\"]", 3),
        ("[\"?\",10]", 2),
    ] {
        let error = Recording::parse(&format!("{head}\n{rest}"), Path::new("x")).err();
        assert!(
            matches!(&error, Some(Error::Recording { line: found, .. }) if *found == line),
            "{error:?}"
        );
    }
}

#[test]
fn keys_written_late_mark_a_busy_host() {
    let mut tape = Tape::new();
    for at in 0..20 {
        tape = tape.key(1000 + at * 100, "x");
    }
    assert_eq!(tape.0.lateness(), None);
    for entry in &mut tape.0.entries {
        if let Entry::Input { note, .. } = entry {
            note.press -= 9_000;
        }
    }
    assert_eq!(tape.0.lateness(), Some(9));
    tape.0.header.uplink = Some("rtt50-stall".to_owned());
    assert_eq!(tape.0.lateness(), None);
}
