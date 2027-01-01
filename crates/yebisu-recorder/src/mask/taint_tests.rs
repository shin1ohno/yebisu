//! Values in pieces, and values while they are typed.

use super::*;

const VALUE: &str = "sk-ant-api03-Zx8Qw7Er6Ty5Ui4Op3As2Df1Gh0Jk9";

fn found(memory: &Memory, text: &str) -> Vec<(String, bool)> {
    let mut found = Vec::new();
    memory.find(text, |range, key| found.push((text[range].to_owned(), key)));
    found
}

fn echoes(draft: &Draft, line: &str) -> Vec<(String, bool)> {
    let mut found = Vec::new();
    draft.find(line, |echo| {
        found.push((line[echo.range].to_owned(), echo.grown))
    });
    found
}

#[test]
fn every_fragment_of_eight_is_known() {
    let mut memory = Memory::new(b"key");
    assert_eq!(found(&memory, VALUE), []);
    assert!(memory.learn(VALUE, 13, false));
    assert!(!memory.learn(VALUE, 13, false), "nothing new");
    let secret = &VALUE[13..];
    for start in 0..=secret.len() - WINDOW {
        for end in start + WINDOW..=secret.len() {
            let text = format!("日本 {} 語", &secret[start..end]);
            assert_eq!(
                found(&memory, &text),
                [(secret[start..end].to_owned(), false)]
            );
        }
    }
    // The part that all such tokens share proves nothing.
    assert_eq!(found(&memory, "sk-ant-api03-other"), []);
    assert_eq!(found(&memory, "Zx8Qw7E"), []);
}

#[test]
fn words_and_runs_are_never_learned() {
    let mut memory = Memory::new(b"key");
    memory.learn("Compiling-AAAAAAAAAAAA-yebisurecorder", 0, false);
    for text in ["Compiling", "AAAAAAAAAAAA", "yebisurecorder"] {
        assert_eq!(found(&memory, text), [], "{text}");
    }
    memory.learn(
        "b3BlbnNzaC1rZXktdjEAAAAABG5vbmUAAAAEbm9uZQAAAAAAAAABAAAAMwAAAAtzc2gtZW",
        0,
        true,
    );
    assert_eq!(found(&memory, "b3BlbnNzaC1rZXktdjEAAAAABG5vbmU"), []);
}

#[test]
fn copies_in_base64_and_digits_are_known_too() {
    let mut memory = Memory::new(b"key");
    memory.learn_encoded(VALUE, 13);
    for before in ["", "a", "ab", "token="] {
        let text = format!("{before}{VALUE}\n");
        let encoded = crate::mask::scenarios::base64(text.as_bytes());
        let found = found(&memory, &encoded);
        assert_eq!(found.len(), 1, "{before:?}");
        // All of it but the ends, which depend on what is next to the value.
        let secret = (VALUE.len() - 13) * 4 / 3;
        assert!(found[0].0.len() + 5 >= secret, "{before:?} {found:?}");
    }
    let digits: String = VALUE.bytes().map(|byte| format!("{byte:02x}")).collect();
    assert_eq!(found(&memory, &digits), [(digits[26..].to_owned(), false)]);
    // The part that everybody knows is in no copy.
    let public = crate::mask::scenarios::base64(b"sk-ant-api03-");
    assert_eq!(found(&memory, &public), []);
}

#[test]
fn a_line_of_a_key_is_told_from_other_values() {
    let mut memory = Memory::new(b"key");
    memory.learn("8Kx2Vq9Lm4Tz7Wb1Yc6Nd3Rf5Hg0Js8P", 0, true);
    memory.learn(VALUE, 13, false);
    assert_eq!(
        found(&memory, "x 2Vq9Lm4Tz7W x"),
        [("2Vq9Lm4Tz7W".to_owned(), true)]
    );
    assert_eq!(
        found(&memory, "x Qw7Er6Ty5Ui x"),
        [("Qw7Er6Ty5Ui".to_owned(), false)]
    );
}

#[test]
fn the_oldest_values_make_room() {
    let mut memory = Memory::new(b"key");
    let mut state = 1_u64;
    let mut value = || -> String {
        (0..64)
            .map(|_| {
                state = state
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                char::from(
                    b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-_"
                        [(state >> 58) as usize],
                )
            })
            .collect()
    };
    let first = value();
    memory.learn(&first, 0, false);
    let last = (0..5_000).map(|_| value()).inspect(|value| {
        memory.learn(value, 0, false);
    });
    let last = last.last().unwrap_or_default();
    assert!(memory.count <= MAX_WINDOWS);
    assert_eq!(found(&memory, &first), []);
    assert_eq!(found(&memory, &last), [(last.clone(), false)]);
}

#[test]
fn a_draft_is_found_after_the_same_words() {
    let line = "$ export DB_PASSWORD=hunter2hunter2";
    let draft = Draft::new(line, &(21..35), false);
    let one = |line: &str| echoes(&draft, line);
    assert_eq!(one("$ export DB_PASSWORD=h"), [("h".to_owned(), false)]);
    assert_eq!(
        one("> $ export DB_PASSWORD=hunt │"),
        [("hunt".to_owned(), false)]
    );
    // A mistake that was corrected later goes too, and so does more of it.
    assert_eq!(
        one("$ export DB_PASSWORD=hunter3!"),
        [("hunter3!".to_owned(), false)]
    );
    assert_eq!(
        one("$ export DB_PASSWORD=hunter2hunter2x;"),
        [("hunter2hunter2x".to_owned(), true)]
    );
    assert_eq!(
        one("$ export DB_PASSWORD=hunter2hunter2です"),
        [("hunter2hunter2".to_owned(), false)]
    );
    for other in [
        "$ export DB_PASSWORD=",
        "$ export DB_PASSWORD=hello",
        "hunter2hunter2",
        "$ export DB_NAME=h",
    ] {
        assert_eq!(one(other), [], "{other}");
    }
}

#[test]
fn a_draft_without_words_before_it_begins_the_line() {
    let draft = Draft::new(VALUE, &(0..VALUE.len()), true);
    assert_eq!(echoes(&draft, "sk"), [("sk".to_owned(), false)]);
    assert_eq!(
        echoes(&draft, "│ sk-ant- │"),
        [("sk-ant-".to_owned(), false)]
    );
    for other in ["a task-an s", "s is a letter", "sk is not enough"] {
        assert_eq!(echoes(&draft, other), [], "{other}");
    }
}

#[test]
fn a_narrow_field_shows_the_end_and_more() {
    let draft = Draft::new(VALUE, &(0..VALUE.len()), true);
    assert_eq!(echoes(&draft, "<Gh0Jk9Lz"), [("Gh0Jk9Lz".to_owned(), true)]);
    assert_eq!(echoes(&draft, "<0Jk9"), [("0Jk9".to_owned(), false)]);
    assert_eq!(echoes(&draft, "x0Jk9Lz"), []);
    // A password that only its label gave away is not looked for like that.
    let weak = Draft::new("password: swordfish", &(10..19), false);
    assert_eq!(echoes(&weak, "blowfish"), []);
}

#[test]
fn a_line_with_a_draft_has_a_sign_of_it() {
    let bare = Draft::new(VALUE, &(0..VALUE.len()), true);
    let named = Draft::new("$ export TOKEN=q7Zt3Lw9", &(15..23), false);
    let has_sign = |draft: &Draft, line: &str| draft.signs().any(|sign| line.contains(sign));
    // From the first letter on that is not in every such token.
    for end in 14..VALUE.len() {
        assert!(has_sign(&bare, &format!("> {}", &VALUE[..end])), "{end}");
    }
    assert!(has_sign(&bare, "<0Jk9") && !has_sign(&bare, "sk-ant-api03-"));
    assert!(has_sign(&named, "$ export TOKEN=q") && !has_sign(&named, "q7Zt"));
}

/// Once the name of a folder is known, the files in it are no more of it: each would
/// be covered everywhere from then on.
#[test]
fn what_stands_behind_a_folder_is_no_part_of_its_name() {
    let draft = Draft::new(VALUE, &(0..VALUE.len()), true);
    let bare = |more: &str| echoes(&draft, &format!("{VALUE}{more}"));
    for path in ["/main.rs", "/src/lib.rs", "/Cargo.toml", ".tar.gz"] {
        assert_eq!(bare(path)[0], (VALUE.to_owned(), false), "{path}");
    }
    for more in ["x4", "/K7x/bP3", "-Zt4/Ab3Cd4"] {
        assert_eq!(bare(more)[0], (format!("{VALUE}{more}"), true), "{more}");
    }
    let signs = "q7Zt3Lw9Xk2!#%&";
    let draft = Draft::new(signs, &(0..signs.len()), true);
    for line in [signs, "x !#%&", "!#%&/main.rs", "q7Zt3Lw9Xk2!#%&/main.rs"] {
        for echo in echoes(&draft, line) {
            assert!(line.contains(&echo.0), "{line}: {echo:?}");
        }
    }
}
