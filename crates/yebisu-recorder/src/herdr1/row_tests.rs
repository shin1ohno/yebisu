use super::*;

fn text(rows: &[Row]) -> Vec<String> {
    rows.iter().map(Row::text).collect()
}

#[test]
fn an_answer_becomes_rows_with_their_colours() {
    let rows = parse(
        "\x1b[0m\x1b[38;5;1mred\x1b[0m plain \x1b[0m\x1b[1m\x1b[48;5;4mbold\x1b[0m 日本語  \r\n\r\nlast\r\n\r\n",
        40,
    );
    assert_eq!(text(&rows), ["red plain bold 日本語  ", "", "last"]);
    let styles: Vec<&str> = rows[0]
        .spans
        .iter()
        .map(|span| span.style.as_str())
        .collect();
    assert_eq!(styles, ["\x1b[38;5;1m", "", "\x1b[1m\x1b[48;5;4m", ""]);
    assert_eq!(rows[0].width(), 23);
    assert!(rows[1].is_blank());
}

#[test]
fn a_colour_goes_on_in_the_next_row() {
    let rows = parse("\x1b[31mone\r\ntwo\x1b[m\r\nthree", 40);
    assert_eq!(rows[1].spans[0].style, "\x1b[31m");
    assert_eq!(rows[2].spans[0].style, "");
}

#[test]
fn nothing_but_text_and_colours_passes() {
    let hostile = "a\x1b[2Jb\x1b[5;5Hc\x1b]52;c;aGk=\x07d\x1b[?1049he\x07f\x1b[31;x1mg\x1b[38:2::1:2:3mh\x1b[";
    let rows = parse(hostile, 40);
    let row = &rows[0];
    assert!(!row.text().chars().any(char::is_control), "{row:?}");
    assert_eq!(row.text(), "abc]52;c;aGk=def1mgh");
    assert_eq!(
        row.spans.last().map(|span| span.style.as_str()),
        Some("\x1b[38:2::1:2:3m")
    );
}

#[test]
fn an_answer_is_bounded() {
    assert_eq!(parse(&"x\r\n".repeat(5000), 50).len(), 50);
    let endless = "\x1b[1m".repeat(10_000) + "x";
    assert!(parse(&endless, 1)[0].spans[0].style.len() <= MAX_STYLE);
    let wide = "e\u{301}".repeat(MAX_ROW);
    assert!(parse(&wide, 1)[0].text().len() <= MAX_ROW);
}

#[test]
fn a_line_folds_where_a_terminal_wraps() {
    assert_eq!(fold("", 10), [""]);
    assert_eq!(fold("0123456789", 10), ["0123456789"]);
    assert_eq!(fold("0123456789a", 10), ["0123456789", "a"]);
    // A wide character does not fit into the last cell.
    assert_eq!(fold("123456789日本", 10), ["123456789", "日本"]);
    // A mark belongs to the letter before it, even at the edge.
    assert_eq!(fold("012345678e\u{301}x", 10), ["012345678e\u{301}", "x"]);
    assert_eq!(fold("日本", 0), ["日", "本"]);
}
