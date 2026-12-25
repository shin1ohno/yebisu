use super::*;
use crate::normal::signs_agree;

fn folded(text: &str) -> String {
    let mut out = String::new();
    fold(text, &mut out);
    out
}

fn marked(text: &str) -> String {
    let mut out = String::new();
    mark(text, &mut out);
    out
}

#[test]
fn the_signs_are_those_that_folding_drops() {
    let mut text = String::new();
    for c in '\0'..=char::MAX {
        text.clear();
        text.push(c);
        let kept = [">", "|"].map(|sign| signs_agree(&text, sign));
        assert_eq!([sign(c) == Some('>'), sign(c) == Some('|')], kept, "{c:?}");
        assert!(kept == [false; 2] || folded(&text).is_empty(), "{c:?}");
    }
}

#[test]
fn signs_are_marked_where_they_were() {
    for (text, expected) in [
        ("cargo test", "cargotest"),
        ("a | b", "a|b"),
        ("> foo ｜＞ Bar |", ">foo|>bar|"),
        ("a >> b >>>| c", "a>>b>|c"),
        ("─ > か\u{3099} ㍿|", ">が株式会社|"),
        ("||", "||"),
        ("", ""),
        ("x ≯ y", "x≯y"),
        ("x >\u{338} > y", "x≯>y"),
    ] {
        assert_eq!(marked(text), expected, "{text}");
        let mut plain = String::new();
        unmark(&marked(text), &mut plain);
        assert_eq!(plain, folded(text), "{text}");
    }
}

#[test]
fn a_tail_stops_at_the_end_of_a_text() {
    assert_eq!(tail("abc\nde>f", 64), "de>f");
    assert_eq!(tail("abc\nde>f", 1), ">f");
    assert_eq!(tail("abc\nde>f", 2), "e>f");
    assert_eq!(tail("検索の結果>", 2), "結果>");
    assert_eq!(tail("abc\n", 2), "");
    assert_eq!(tail("", 2), "");
}
