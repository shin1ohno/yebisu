use super::*;

#[test]
fn a_hosts_words_are_one_short_plain_line() {
    assert_eq!(excerpt(b""), "");
    assert_eq!(excerpt(b"  a\r\n\tb  \n"), "a b");
    assert_eq!(
        excerpt(b"\x1b[31mred\x1b[0m \x1b]0;title\x07x\x07"),
        "red x"
    );
    assert_eq!(excerpt("a\u{202e}b\u{200b}c".as_bytes()), "abc");
    let utf16: Vec<u8> = "Wsl/Service/E_INVALIDARG\r\n"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    assert_eq!(excerpt(&utf16), "Wsl/Service/E_INVALIDARG");
}

#[test]
fn a_hosts_long_output_keeps_its_end() {
    let long = format!("{}the reason", "é ".repeat(5000));
    let shown = excerpt(long.as_bytes());
    assert_eq!(shown.chars().count(), LIMIT);
    assert!(
        shown.starts_with('…') && shown.ends_with("the reason"),
        "{shown}"
    );
}

/// The marks left out only after something they can change: a run of them, or
/// one at the start or after a letter, can carry a text nobody sees.
#[test]
fn a_joiner_or_a_look_stays_only_where_it_does_something() {
    let read = |text: &str| {
        let mut out = String::new();
        for c in text.chars() {
            out.push(seen(c, out.chars().next_back()));
        }
        out
    };
    for text in [
        "👩\u{200d}💻",
        "🏳\u{fe0f}\u{200d}🌈",
        "👍🏽 ©\u{fe0f} ❤\u{fe0e}",
        "1\u{fe0f}\u{20e3} #\u{fe0f}\u{20e3}",
        "क्\u{200d}ष",
    ] {
        assert_eq!(read(text), text);
    }
    for (text, shown) in [
        ("\u{200d}a", "\u{fffd}a"),
        ("é\u{200d}\u{200d}b", "é\u{200d}\u{fffd}b"),
        ("\u{200b}\u{200d}", "\u{fffd}\u{fffd}"),
        ("a\u{fe0f}b", "a\u{fffd}b"),
        ("❤\u{fe0f}\u{fe0e}\u{fe0f}", "❤\u{fe0f}\u{fffd}\u{fffd}"),
        ("\u{fe0f}", "\u{fffd}"),
        ("1\u{200d}2", "1\u{fffd}2"),
        ("\u{3000}\u{fe0f}", "\u{3000}\u{fffd}"),
    ] {
        assert_eq!(read(text), shown, "{text:?}");
    }
    // The rest of what Unicode says to draw as nothing.
    for c in [
        '\u{17b4}',
        '\u{17b5}',
        '\u{180b}',
        '\u{180d}',
        '\u{180f}',
        '\u{fff0}',
        '\u{fff8}',
        '\u{1bca0}',
        '\u{1bca3}',
        '\u{1d173}',
        '\u{1d17a}',
    ] {
        assert_eq!(seen(c, Some('é')), '\u{fffd}', "{c:?}");
    }
}
