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
