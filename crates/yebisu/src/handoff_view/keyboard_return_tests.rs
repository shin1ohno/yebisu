//! A hidden software keyboard comes back with one tap on the terminal, in
//! both Start modes. This sees yebisu ask for it; only a device shows
//! that UIKit then brings the keyboard up.
use super::touch_selection_fixture::*;
use crate::shell::key_band::Action;
use gpui::{TestAppContext, TouchPhase};
use sheprd_client::protocol::ClientPaneInputEvent;
use std::sync::mpsc;

#[gpui::test]
fn review_10018315133_a_tap_on_the_terminal_brings_the_hidden_keyboard_back(
    cx: &mut TestAppContext,
) {
    for drag_select in [true, false] {
        let (view, cx, wire) = connected(cx, "keyboard-return");
        let (records, recorded) = mpsc::sync_channel(1 << 12);
        view.update(cx, |this, _| {
            this.handoff.drag_select = drag_select;
            this.observation = crate::observation::Observation::injected(records);
        });
        cx.run_until_parked();
        // Showing the terminal asks once by itself, as soon as input is ready:
        // the resize it sent may still hold that request back here.
        ready(&view, cx);
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        assert!(!view.read_with(cx, |this, _| this.terminal.restore_keys));
        while recorded.try_recv().is_ok() {}
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.terminal_focus.focus(window, cx);
                this.press_key_band(Action::Hide, window, cx);
            })
        });
        let requests = || {
            recorded
                .try_iter()
                .filter(|record| record["kind"] == "keyboard-request")
                .count()
        };
        cx.run_until_parked();
        assert_eq!(requests(), 0, "Start: Drag {drag_select}: before the tap");
        let at = cell(&view, cx, 10, 5);
        ready(&view, cx);
        touch(cx, 95, TouchPhase::Started, at);
        touch(cx, 95, TouchPhase::Ended, at);
        cx.run_until_parked();
        assert_eq!(requests(), 1, "Start: Drag {drag_select}");
        ready(&view, cx);
        cx.simulate_input("a");
        ready(&view, cx);
        view.update(cx, |this, _| this.flush_terminal());
        assert_eq!(
            received(&view, cx, &wire),
            [ClientPaneInputEvent::TextCommit("a".into())],
            "Start: Drag {drag_select}"
        );
    }
}
