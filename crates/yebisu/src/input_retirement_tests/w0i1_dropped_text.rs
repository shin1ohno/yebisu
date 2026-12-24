//! Issue 555: one refused native request must not leave the software keyboard
//! dead until a tap. The native side is the test's own (host contract only).
use super::*;
use crate::palette::tests::support::{Wire, connected};
use std::time::Instant;

fn requests(this: &Smoke) -> usize {
    this.retirement.requests
}

#[gpui::test]
fn issue_555_typing_after_a_refused_retirement_asks_again_and_works(cx: &mut TestAppContext) {
    for marked in [false, true] {
        let (view, cx, wire) = connected(cx, false);
        let Wire::Legacy(wire) = wire else {
            panic!("not a Herdr 1 peer")
        };
        view.update_in(cx, |this, window, cx| {
            adapter::prepare_ready(this, window, cx);
            this.replace_and_mark_text_in_range(None, "old", None, window, cx);
            this.unmark_text(window, cx);
            let ticket = this
                .begin_text_retirement(7)
                .unwrap_or_else(|| panic!("fixture: a discarded composition"));
            this.refuse_text_retirement(&ticket, "Text input paused · native retirement busy");
            let before = requests(this);
            // The software keyboard: no key event and no tap.
            if marked {
                this.replace_and_mark_text_in_range(None, "x", None, window, cx);
            } else {
                this.replace_text_in_range(None, "x", window, cx);
            }
            assert_eq!(requests(this), before + 1, "one request for one drop");
            assert!(this.terminal.input.requires_gesture(), "still fenced");
            this.controlled_text_retirement();
            assert!(!this.terminal.input.requires_gesture());
            this.replace_and_mark_text_in_range(None, "て", None, window, cx);
            this.replace_text_in_range(None, "て", window, cx);
            assert_eq!(requests(this), before + 1, "typing asks for nothing");
            this.replace_text_in_range(None, "end", window, cx);
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut got = Vec::new();
        while got.last().is_none_or(|text| text != "end") {
            let left = deadline.saturating_duration_since(Instant::now());
            let message = wire
                .recv_timeout(left)
                .unwrap_or_else(|e| panic!("{e}: only {got:?} arrived"));
            if let ClientMessage::ClientShellPaneInput { events, .. } = message {
                got.extend(events.into_iter().map(|event| match event {
                    ClientPaneInputEvent::TextCommit(text) => text,
                    other => format!("{other:?}"),
                }));
            }
        }
        assert_eq!(got, ["て", "end"], "marked first: {marked}");
    }
}

/// A closed native field holds text until a tap (#270); typing must not
/// retire anything there.
#[gpui::test]
fn issue_555_text_held_for_a_tap_asks_for_nothing(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, false);
    view.update_in(cx, |this, window, cx| {
        adapter::prepare_ready(this, window, cx);
        this.terminal.input.hold_until_tap("This space was closed.");
        let before = requests(this);
        this.replace_text_in_range(None, "x", window, cx);
        this.replace_and_mark_text_in_range(None, "x", None, window, cx);
        assert_eq!(requests(this), before);
        assert!(this.terminal.input.held_until_tap().is_some());
    });
}

/// UIKit clears its marked text as a client retires. Nothing is typed then,
/// and a request for it would retire the next client too.
#[gpui::test]
fn issue_555_an_empty_mark_in_the_fence_asks_for_nothing(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, false);
    view.update_in(cx, |this, window, cx| {
        adapter::prepare_ready(this, window, cx);
        this.replace_and_mark_text_in_range(None, "old", None, window, cx);
        this.unmark_text(window, cx);
        assert!(this.terminal.input.requires_gesture(), "fixture: fenced");
        let before = requests(this);
        this.replace_and_mark_text_in_range(None, "", None, window, cx);
        this.replace_text_in_range(None, "", window, cx);
        assert_eq!(requests(this), before);
    });
}
