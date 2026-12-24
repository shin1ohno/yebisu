//! The page's terminal: what it packs, encodes and guesses.

use std::error::Error;
use yebisu_typing_page::Terminal;

const LEFT: &str = r#"{"Key":{"code":"Left","modifiers":0,"kind":"Press","repeat_count":1,"shifted_codepoint":null,"generated_text":null,"tracks_release":false,"physical_key_id":null,"windows_record":null}}"#;

type Checked = Result<(), Box<dyn Error>>;

#[test]
fn packs_wide_characters_with_a_spacer() -> Checked {
    let mut term = Terminal::make(4, 1, false)?;
    term.feed("あ".as_bytes());
    term.confirm(0.0)?;
    let cells = term.cells();
    assert_eq!(cells.len(), 16);
    assert_eq!(cells[0], u32::from('あ'));
    assert_eq!(cells[7] & (1 << 16), 1 << 16);
    assert_eq!(term.caret(), [2, 0, 1, 0, 2, 0]);
    Ok(())
}

#[test]
fn numbers_a_cluster_once() -> Checked {
    let mut term = Terminal::make(4, 1, false)?;
    term.feed("e\u{301}e\u{301}".as_bytes());
    term.confirm(0.0)?;
    let cells = term.cells();
    assert_eq!((cells[0], cells[4]), (1 << 31, 1 << 31));
    assert_eq!(term.clusters(), ["e\u{301}"]);
    Ok(())
}

#[test]
fn encodes_a_key_in_the_modes_of_the_program() -> Checked {
    let mut term = Terminal::make(4, 1, false)?;
    assert_eq!(term.bytes(LEFT)?, b"\x1b[D");
    term.feed(b"\x1b[?1h");
    assert_eq!(term.bytes(LEFT)?, b"\x1bOD");
    assert_eq!(term.bytes(r#"{"TextCommit":"日本"}"#)?, "日本".as_bytes());
    assert!(term.bytes("{}").is_err());
    Ok(())
}

#[test]
fn answers_a_program_that_asks_for_the_cursor() -> Checked {
    let mut term = Terminal::make(10, 2, false)?;
    term.feed(b"ab\x1b[6n");
    assert_eq!(term.take_replies(), b"\x1b[1;3R");
    assert!(term.take_replies().is_empty());
    Ok(())
}

#[test]
fn only_the_new_view_guesses() -> Checked {
    for predicts in [false, true] {
        let mut term = Terminal::make(20, 2, predicts)?;
        term.feed(b"$ ");
        term.confirm(0.0)?;
        // Two letters come back, so the echo is proven.
        for (index, letter) in ["a", "b"].into_iter().enumerate() {
            let now = 200.0 * (index as f64 + 1.0);
            term.press(now, &format!(r#"{{"TextCommit":"{letter}"}}"#))?;
            term.feed(letter.as_bytes());
            term.confirm(now + 100.0)?;
        }
        assert!(term.overlay().is_empty());
        term.press(600.0, r#"{"TextCommit":"c"}"#)?;
        let overlay = term.overlay();
        assert_eq!(!overlay.is_empty(), predicts);
        if predicts {
            assert_eq!(overlay[..3], [4, 0, u32::from('c')]);
            assert_eq!(term.caret()[..2], [5, 0]);
        }
    }
    Ok(())
}
