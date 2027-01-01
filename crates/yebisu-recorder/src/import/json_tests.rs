use super::*;
use crate::import::test_support::ok;

fn raw(text: &str) -> &Raw {
    ok(serde_json::from_str(text))
}

#[test]
fn escapes_read_as_what_they_stand_for() {
    let cases = [
        (r#"a\nb\tc\r\b\f\"\\\/"#, "a\nb\tc\r\u{8}\u{c}\"\\/"),
        (r"\u3042\u30a2 plain 日本語", "あア plain 日本語"),
        (r"\ud83d\ude00!", "😀!"),
        // Cut in the middle of a pair, as programs do when they shorten text.
        (r"end \ud83d", "end \u{fffd}"),
        (r"\ud83dx\ude00y", "\u{fffd}x\u{fffd}y"),
        (r"\ud83d\ud83d\ude00", "\u{fffd}😀"),
        (r"\ud83d\n", "\u{fffd}\n"),
    ];
    for (escaped, plain) in cases {
        assert_eq!(unescaped(escaped), plain, "{escaped}");
    }
}

#[test]
fn text_in_pieces_is_the_whole_text() {
    let escaped = r"x\u3042あ\nlong run of words \ud83d\ude00 and \\ more".repeat(20);
    let whole = unescaped(&escaped);
    for step in [1, 2, 3, 7, 64, 1000] {
        let mut text = Text::escaped(&escaped);
        let mut out = String::new();
        let mut goal = step;
        while text.fill(&mut out, goal) {
            goal = out.len() + step;
        }
        assert_eq!(out, whole, "in steps of {step}");
    }
}

#[test]
fn walks_objects_and_lists_only() {
    let mut names = Vec::new();
    assert!(each_entry(
        raw(r#"{"a":1,"b\u0062":[2],"c":{}}"#),
        |name, value| {
            names.push(format!("{name}={}", value.get()));
        }
    ));
    assert_eq!(names, ["a=1", "bb=[2]", "c={}"]);
    // Half a character in a name, and what stands behind it.
    let half = raw(r#"{"a":1,"\ud800":2,"z\"":3}"#);
    let mut names = Vec::new();
    assert!(each_entry(half, |name, _| names.push(name.to_owned())));
    assert_eq!(names, ["a", "\u{fffd}", "z\""]);
    assert_eq!(field(half, "z\"").map(Raw::get), Some("3"));
    assert!(!each_entry(raw("[1]"), |_, _| {}));
    let mut items = 0;
    assert!(each_item(raw("[1, 2, [3]]"), |_| items += 1));
    assert_eq!(items, 3);
    assert!(!each_item(raw("\"text\""), |_| {}));
}

#[test]
fn a_name_is_short_text() {
    let long = format!("\"{}\"", "x".repeat(MAX_SMALL + 1));
    assert_eq!(small(Some(raw(&long))), None);
    assert_eq!(small(Some(raw("12"))), None);
    assert_eq!(small(None), None);
    assert_eq!(small(Some(raw(r#""a\"b""#))).as_deref(), Some("a\"b"));
    assert_eq!(number(Some(raw("-12"))), Some(-12));
    assert_eq!(number(Some(raw("1.5"))), None);
    assert!(is_true(Some(raw("true"))) && !is_true(Some(raw("\"true\""))));
}
