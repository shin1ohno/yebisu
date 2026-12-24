use super::*;

fn parsed(name: &str) -> ClientPaneInputEvent {
    parse(name).unwrap_or_else(|error| panic!("{name}: {error}"))
}

#[test]
fn keys_are_read_as_the_app_sends_them() {
    assert_eq!(parsed("ctrl+a"), key(ClientKeyCode::Char('a'), CONTROL));
    assert_eq!(
        parsed("ctrl+alt+left"),
        key(ClientKeyCode::Left, CONTROL | ALT)
    );
    assert_eq!(parsed("shift+tab"), key(ClientKeyCode::BackTab, SHIFT));
    assert_eq!(parsed("f12"), key(ClientKeyCode::F(12), 0));
    // Printable text is a commit, "+" and "f" included.
    for c in ["x", "+", "f"] {
        assert_eq!(parsed(c), text(c));
    }
    for bad in ["", "ctrl+", "hyper+a", "f99", "word"] {
        assert!(parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn enter_and_escape_leave_the_line() {
    assert!(leaves_input(&parsed("enter")) && leaves_input(&parsed("esc")));
    assert!(!leaves_input(&parsed("shift+enter")) && !leaves_input(&parsed("x")));
}
