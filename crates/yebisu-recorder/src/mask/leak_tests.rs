//! The checker has to find what it is there for.

use super::*;

const SECRET: &str = "q7Zt3Lw9Xk2Vb8Nm4Rf6";

fn planted() -> Planted {
    Planted::new([SECRET, "correct horse battery", "abc12"])
}

#[test]
fn every_form_of_a_fragment_is_found() {
    let planted = planted();
    for text in [
        "x 3Lw9Xk2V x".to_owned(),
        "3Lw\x1b[31m9Xk\x1b[0m2V".to_owned(),
        "│ q7Zt3L │\r\n│ w9Xk2V │".to_owned(),
        "\x1b]52;c;cTdadDNMdzlYazJWYjhObTRSZjY=\x07".to_owned(),
        base64::engine::general_purpose::STANDARD.encode(format!("k={SECRET}")),
        SECRET.bytes().map(|byte| format!("{byte:02x}")).collect(),
        "correcthorse".to_owned(),
        "is abc12 it".to_owned(),
    ] {
        assert!(
            !planted.in_bytes(text.as_bytes(), "text").is_empty(),
            "{text:?}"
        );
    }
    for text in ["q7Zt3Lw", "abc1", "********", "correct"] {
        assert_eq!(
            planted.in_bytes(text.as_bytes(), "text"),
            Vec::new(),
            "{text:?}"
        );
    }
    let leaks = planted.in_bytes(format!("ab {SECRET}").as_bytes(), "text");
    let place = "text, byte 3".to_owned();
    assert_eq!(
        leaks[0],
        Leak {
            secret: 0,
            bytes: SECRET.len(),
            place
        }
    );
}

#[test]
fn screens_that_were_gone_are_looked_at() {
    let planted = planted();
    // Drawn from the end to the start, and erased before the event is over.
    let mut bytes = Vec::new();
    for (at, character) in SECRET.char_indices().rev() {
        bytes.extend(format!("\x1b[2;{}H{character}", at + 1).into_bytes());
    }
    bytes.extend(b"\x1b[2J");
    let leaks = planted.in_events(40, 5, &[(Moment(1), Event::Output(bytes))]);
    assert!(
        leaks.iter().any(|leak| leak.bytes == SECRET.len()),
        "{leaks:?}"
    );
    let title = Event::Title(format!("x {SECRET}"));
    assert!(!planted.in_events(40, 5, &[(Moment(1), title)]).is_empty());
}

#[test]
fn files_and_their_names_are_looked_at() {
    let directory = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
    let below = directory.path().join("a/b");
    fs::create_dir_all(&below).unwrap_or_else(|e| panic!("{e}"));
    fs::write(below.join("clean"), "nothing").unwrap_or_else(|e| panic!("{e}"));
    let planted = planted();
    let leaks = || {
        planted
            .in_directory(directory.path())
            .unwrap_or_else(|e| panic!("{e}"))
    };
    assert_eq!(leaks(), Vec::new());
    fs::write(below.join("bad"), format!("..{SECRET}")).unwrap_or_else(|e| panic!("{e}"));
    assert!(leaks().iter().any(|leak| leak.place.contains("a/b/bad")));
    fs::write(below.join(SECRET), "").unwrap_or_else(|e| panic!("{e}"));
    assert!(
        leaks()
            .iter()
            .any(|leak| leak.place.starts_with("a file name"))
    );
    assert!(planted.in_directory(&below.join("none")).is_err());
}
