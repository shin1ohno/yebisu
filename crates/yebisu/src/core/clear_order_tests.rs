//! What reaches the emulator, byte for byte.
use super::*;

fn read(input: &str) -> String {
    let mut text = String::new();
    ClearOrder(input.as_bytes())
        .read_to_string(&mut text)
        .unwrap_or_else(|e| panic!("read: {e}"));
    text
}

#[test]
fn issue_417_erase_history_comes_after_the_screen_it_was_sent_with() {
    let after = "\x1b[H\x1b[2J\x1b[3J";
    for (sent, read_as) in [
        ("\x1b[3J\x1b[H\x1b[2J", after),
        ("\x1b[3J\x1b[2J\x1b[H", "\x1b[2J\x1b[3J\x1b[H"),
        // Twice in a row, and history erased again before the screen.
        (
            "\x1b[3J\x1b[H\x1b[2J\x1b[H\x1b[2J",
            "\x1b[H\x1b[2J\x1b[H\x1b[2J\x1b[3J",
        ),
    ] {
        assert_eq!(read(sent), read_as, "{sent:?}");
        assert_eq!(
            read(&format!("before{sent}$ after")),
            format!("before{read_as}$ after")
        );
    }
}

#[test]
fn issue_417_everything_else_passes_as_it_came() {
    for text in [
        "",
        "\x1b[3J",
        "\x1b[H\x1b[2J\x1b[3J",
        "\x1b[3Jtext\x1b[H\x1b[2J",
        "\x1b[3J\x1b[5;1H\x1b[2J",
        "\x1b[3J\x1b[H\x1b[2",
        "\x1b[3J\x1b[3J",
        "\x1b[2J\x1b[H",
    ] {
        assert_eq!(read(text), text);
    }
}
