//! What is typed while the terminal changes its size waits for it, and leaves
//! with the next poll once the size is right, also when no frame comes then:
//! the size can be right again by a paint alone, and a quiet program draws
//! nothing until it gets the key.
use super::*;
use gpui::TestAppContext;
use sheprd_client::ConnectOptions;
use window::{events, herdr1, text};

#[gpui::test]
fn a_letter_that_waited_for_the_size_leaves_without_a_new_frame(cx: &mut TestAppContext) {
    let (view, cx, receipts) = herdr1(cx, false);
    view.update(cx, |this, cx| {
        // Nothing is on its way from the peer any more.
        let deadline = Instant::now() + Duration::from_secs(5);
        while this.terminal.link.take_update().is_some() {
            assert!(Instant::now() < deadline, "the peer goes on");
        }
        let mut other = ConnectOptions::default();
        other.surface_size.cols = 7;
        this.terminal.size = Some(other);
        this.refresh_terminal_input();
        let typed = this.terminal.input.commit("e");
        this.send_terminal(typed.unwrap_or_else(|| panic!("typing refused")));
        assert!(!this.terminal.input.flushed(), "sent at another size");
        this.terminal.size = None;
        this.refresh_terminal_input();
        this.poll_terminal(cx);
        assert!(this.terminal.input.flushed(), "the letter waits on");
    });
    assert_eq!(events(&view, cx, &receipts), [text("e")]);
}
