//! App Store review 2525446159: Unicode and emoji typed on the command line.
use super::*;

/// A joined emoji, an accented letter and a kanji committed at once reach the
/// host whole, in one piece and once.
#[gpui::test]
fn review_2525446159_a_joined_emoji_is_typed_whole_and_once(cx: &mut TestAppContext) {
    const TEXT: &str = "👩🏽\u{200d}💻é界";
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (client, receipts) = mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer {e}"));
    view.update(cx, |this, _| adapter::install(this, client));
    adapter::wait_frame(&view, cx, adapter::has_destination);
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            adapter::prepare_ready(this, window, cx);
            this.replace_text_in_range(None, TEXT, window, cx);
            let handle = this.terminal.link.handle.as_ref();
            handle
                .unwrap_or_else(|| panic!("handle"))
                .send_input(
                    "boot-v1",
                    "w1:p1",
                    [ClientPaneInputEvent::Paste("typed-end".into())],
                )
                .unwrap_or_else(|e| panic!("sentinel {e}"));
        })
    });
    let end = ClientPaneInputEvent::Paste("typed-end".into());
    let mut events = Vec::new();
    while !events.contains(&end) {
        let message = receipts
            .recv_timeout(Duration::from_secs(5))
            .unwrap_or_else(|e| panic!("wire {e}: {events:?}"));
        if let ClientMessage::ClientShellPaneInput {
            pane_id,
            events: batch,
        } = message
        {
            assert_eq!(pane_id, "w1:p1");
            events.extend(batch);
        }
    }
    assert_eq!(events, [ClientPaneInputEvent::TextCommit(TEXT.into()), end]);
}
