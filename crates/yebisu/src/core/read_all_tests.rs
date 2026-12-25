use super::*;

fn emulator(cols: u16, rows: u16, text: &str) -> Emulator {
    let size = Size::new(cols, rows).unwrap_or_else(|e| panic!("{e}"));
    let mut emulator = Emulator::new(size, CORE_SCROLLBACK_LINES);
    emulator.feed(text.as_bytes());
    emulator
}

#[test]
fn issue_871_every_row_is_read_once_without_the_blank_end() {
    let text = "abcdefghijklm\r\n\r\n日本語\r\nd\r\ne\r\nf\r\ng\r\n\r\n";
    let mut emulator = emulator(10, 4, text);
    assert_eq!(
        all_text(&mut emulator, false).as_deref(),
        Some("abcdefghij\nklm\n\n日本語\nd\ne\nf\ng")
    );
    assert_eq!(
        all_text(&mut emulator, true).as_deref(),
        Some("abcdefghijklm\n\n日本語\nd\ne\nf\ng")
    );
}

#[test]
fn issue_871_more_than_a_copy_takes_is_refused() {
    let line = "x".repeat(200) + "\r\n";
    let mut emulator = emulator(200, 24, &line.repeat(TEXT_LIMIT / 200 + 100));
    assert_eq!(all_text(&mut emulator, false), None);
}
