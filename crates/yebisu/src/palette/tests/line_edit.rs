//! Shell line editing chords in the open palette (#196).
use super::support::{Wire, connected};
use crate::input::tests::line_edit::text;
use gpui::TestAppContext;
use sheprd_client::protocol::ClientMessage;

/// The open palette over a terminal: its chords stay out of the pane.
#[gpui::test]
fn issue_196_the_palettes_chords_reach_no_terminal(cx: &mut TestAppContext) {
    for core in [false, true] {
        let (view, cx, wire) = connected(cx, core);
        cx.simulate_keystrokes("cmd-shift-p");
        cx.run_until_parked();
        let field = view.read_with(cx, |this, _| {
            this.actions
                .palette
                .session
                .as_ref()
                .map(|session| session.field.clone())
        });
        let field = field.unwrap_or_else(|| panic!("the palette is closed"));
        cx.simulate_input("split right pane");
        for (keys, left) in [
            ("ctrl-h", "split right pan"),
            ("ctrl-w", "split right "),
            ("ctrl-a ctrl-d", "plit right "),
            ("ctrl-e ctrl-u", ""),
        ] {
            cx.simulate_keystrokes(keys);
            cx.run_until_parked();
            assert_eq!(text(&field, cx), left, "{keys}");
        }
        for _ in 0..40 {
            view.update(cx, |this, cx| this.poll_terminal(cx));
            cx.run_until_parked();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let typed = match &wire {
            Wire::Legacy(wire) => wire
                .try_iter()
                .filter(|message| matches!(message, ClientMessage::ClientShellPaneInput { .. }))
                .count(),
            Wire::Core(wire) => wire.try_iter().filter(|(channel, _)| *channel != 0).count(),
        };
        assert_eq!(typed, 0, "Herdr 2 {core}: a chord reached the pane");
    }
}
