//! Untrusted text: nothing hidden, nothing reordered, never over its limit.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use support::{Random, Script};
use yebisu_bell_core::text::{REPLACEMENT, clean, clean_line, cut, hides_its_end, is_plain, start};

/// Unicode's `Default_Ignorable_Code_Point` without the variation selectors
/// that emoji need, and every format character with a bidirectional or joining
/// effect. Written from the Unicode tables, not from the code under test.
const HIDDEN: &[(u32, u32)] = &[
    (0x00, 0x08),
    (0x0b, 0x0c),
    (0x0e, 0x1f),
    (0x7f, 0x9f),
    (0xad, 0xad),
    (0x34f, 0x34f),
    (0x61c, 0x61c),
    (0x115f, 0x1160),
    (0x17b4, 0x17b5),
    (0x180b, 0x180f),
    (0x200b, 0x200f),
    (0x2028, 0x202e),
    (0x2060, 0x206f),
    (0x3164, 0x3164),
    (0xfeff, 0xfeff),
    (0xffa0, 0xffa0),
    (0xfff0, 0xfffb),
    (0x13430, 0x1343f),
    (0x1bca0, 0x1bca3),
    (0x1d173, 0x1d17a),
    (0xe0000, 0xe0fff),
];

#[test]
fn every_hidden_character_becomes_visible() {
    for (first, last) in HIDDEN {
        for character in (*first..=*last).filter_map(char::from_u32) {
            assert!(!is_plain(character), "{character:?}");
            let text = format!("a{character}b");
            assert_eq!(clean(&text), format!("a{REPLACEMENT}b"), "{character:?}");
        }
    }
}

/// The other way round: only what is on the list, line breaks and tabs change.
#[test]
fn no_other_character_changes() {
    let mut changed = 0;
    for character in char::MIN..=char::MAX {
        let hidden = HIDDEN
            .iter()
            .any(|(first, last)| (*first..=*last).contains(&u32::from(character)));
        if hidden || matches!(character, '\t' | '\n' | '\r') {
            changed += 1;
            continue;
        }
        assert!(is_plain(character), "{character:?}");
    }
    assert!(changed < 5_000);
    let kept = "許可しますか？ が ｶﾞ ❤️ 🇯🇵 👍🏽 é ẍ עברית العربية ⠀";
    assert_eq!(clean(kept), kept);
}

#[test]
fn escape_sequences_lose_their_escape() {
    assert_eq!(clean("\u{1b}[31mrm\u{1b}[0m"), "�[31mrm�[0m");
    assert_eq!(clean("\u{9b}2J\u{7}"), "�2J�");
    // Text shown backwards, which would turn one command into another.
    assert_eq!(clean("rm \u{202e}cod\u{202c}"), "rm �cod�");
}

#[test]
fn line_endings_and_tabs_are_normal_text() {
    assert_eq!(clean("a\r\nb\rc\n\r\n\td"), "a\nb\nc\n\n    d");
    assert_eq!(clean("\r"), "\n");
    assert_eq!(clean(""), "");
    assert_eq!(clean_line("  a \r\n\t b\u{3000}c\u{a0} "), "a b c");
    assert_eq!(clean_line(" \n\t "), "");
}

#[test]
fn cleaning_twice_changes_nothing() {
    let mut random = Random::new(7);
    for _ in 0..2_000 {
        let text: String = (0..random.below(40))
            .filter_map(|_| char::from_u32(random.below(0x3000) as u32))
            .collect();
        let once = clean(&text);
        assert_eq!(clean(&once), once);
        assert!(
            once.chars()
                .all(|character| character == '\n' || is_plain(character))
        );
        let line = clean_line(&text);
        assert_eq!(clean_line(&line), line);
        assert!(!line.contains('\n'));
    }
}

/// Every limit from 0 to beyond the text, for text of one to four byte characters.
#[test]
fn a_cut_keeps_both_ends_and_the_limit() {
    let mut random = Random::new(11);
    for script in Script::ALL {
        for length in [0, 1, 5, 40, 90] {
            let text = random.text(script, length);
            for limit in 0..=text.len() + 2 {
                let (shown, was_cut) = cut(&text, limit);
                assert!(shown.len() <= limit, "{script:?} {length} {limit}");
                assert_eq!(was_cut, text.len() > limit);
                if !was_cut {
                    assert_eq!(shown, text);
                } else if limit >= 5 {
                    let (head, tail) = shown.split_once(" … ").unwrap();
                    assert!(text.starts_with(head) && text.ends_with(tail));
                    // At most one character is lost at each side of the gap.
                    assert!(shown.len() + 6 >= limit, "{script:?} {length} {limit}");
                    assert!(limit < 20 || !tail.is_empty());
                } else {
                    assert!(text.starts_with(&shown));
                }
            }
        }
    }
}

/// The dangerous end of a long command stays visible.
#[test]
fn the_end_of_a_long_command_stays() {
    let command = format!("echo {} ; rm -rf ~", "x".repeat(5_000));
    let (shown, was_cut) = cut(&command, 900);
    assert!(was_cut && shown.starts_with("echo xxx") && shown.ends_with("xxx ; rm -rf ~"));
}

/// Both sides of every edge, and each filler that draws nothing.
#[test]
fn a_gap_or_many_lines_can_hide_an_end() {
    let gap = |filler: &str, count| hides_its_end(&format!("ls{}rm", filler.repeat(count)));
    for filler in [" ", "\u{a0}", "\u{3000}", "\u{2003}", "\u{2800}"] {
        assert_eq!([gap(filler, 40), gap(filler, 41)], [false, true]);
    }
    assert_eq!([gap("\n", 4), gap("\n", 5)], [false, true]);
    // Spaces on the empty lines, and selectors that draw nothing themselves.
    assert!(gap(" \n", 5) && gap("\n\u{3000}", 5));
    assert!(gap(" \u{fe0f}", 21) && gap("\n\u{fe0e}", 5));
    // Lines with something on them.
    for filler in ["\n#", "\n.", "\n:", "\ntrue"] {
        assert_eq!([gap(filler, 29), gap(filler, 30)], [false, true]);
    }
}

#[test]
fn ordinary_text_hides_nothing() {
    let script = format!(
        "cat > a.py <<'EOF'\nimport os\n\n\ndef main():\n{}return 1\n\n\n\nmain()\nEOF\n",
        "    ".repeat(9)
    );
    for text in ["", "ls", " ", "計画\n\n1. 試験 ❤️ ❤️ ❤️\n2. 実装", &script] {
        assert!(!hides_its_end(text), "{text}");
    }
    // A full body without line feeds is as high as a body may be.
    assert!(!hides_its_end(&"word ".repeat(180)));
}

#[test]
fn a_start_is_marked_when_more_follows() {
    let mut random = Random::new(13);
    for script in Script::ALL {
        let text = random.text(script, 60);
        for limit in 0..=text.len() + 2 {
            let shown = start(&text, limit);
            assert!(shown.len() <= limit);
            if limit >= text.len() {
                assert_eq!(shown, text);
            } else if limit >= 3 {
                assert!(text.starts_with(shown.strip_suffix('…').unwrap()));
            } else {
                assert_eq!(shown, "");
            }
        }
    }
}
