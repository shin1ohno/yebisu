//! Issue 140: while the forward sheet is open, hardware keys and typed text
//! go to its port field; neither reaches the terminal or the remote shell.
//! Closing the sheet gives the terminal the cursor back, without a tap.
use crate::input_port::{Surface, tests::support, world::field};
use gpui::TestAppContext;

#[gpui::test]
fn forward_sheet_keys_never_reach_terminal(cx: &mut TestAppContext) {
    let mut desk = support::terminal(cx);
    desk.press("a");
    assert_eq!(desk.received(), ["w1:p1:a"], "positive control");
    desk.update(|this, window, cx| {
        this.setup.hosts = vec!["sandbox".into()];
        this.open_forward_sheet("sandbox".into(), window, cx);
        assert_eq!(this.top_surface(), Some(Surface::Forward));
        assert!(this.input_modal());
        assert!(!this.terminal_has_keys());
        assert!(this.field_has_cursor(field::PORT), "no cursor in the field");
    });
    for key in ["l", "s", "enter", "ctrl-c"] {
        desk.press(key);
    }
    desk.insert("ls");
    desk.insert("12");
    assert_eq!(desk.received(), [""; 0], "input reached the remote shell");
    desk.update(|this, window, cx| {
        assert!(
            this.forward_sheet_open(),
            "Return on an empty field keeps the sheet"
        );
        assert_eq!(this.field_text(field::PORT), Some("12"), "digits only");
        this.close_forward_sheet(window, cx);
        assert!(this.terminal_has_keys(), "the keys did not come back");
    });
    desk.press("z");
    assert_eq!(desk.received(), ["w1:p1:z"]);
}
