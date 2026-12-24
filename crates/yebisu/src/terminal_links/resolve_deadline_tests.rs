//! A resolution Herdr never answers is given up after five seconds.
use super::*;
use crate::event_loop::tests::{SOON, ago, driven, elapse};
use gpui::TestAppContext;

#[gpui::test]
fn an_unanswered_resolution_is_given_up_without_a_poll(cx: &mut TestAppContext) {
    let view = driven(cx);
    view.update(cx, |this, cx| {
        if let Ok(mut live) = this.terminal.link.inbox.lock() {
            live.link_resolve.ticket = Some(Ticket {
                request: "never-answered".into(),
                purpose: Purpose::CommandOpen,
                boot: "boot".into(),
                origin: (0, 0),
                cell: (0, 0),
                sent: ago(TIMEOUT - SOON),
            });
        }
        cx.notify();
    });
    let waits = |this: &Smoke| {
        let live = this.terminal.link.inbox.lock();
        live.is_ok_and(|live| live.link_resolve.ticket.is_some())
    };
    cx.run_until_parked();
    assert!(view.read_with(cx, |this, _| waits(this)));
    elapse(cx, SOON * 2);
    assert!(!view.read_with(cx, |this, _| waits(this)), "still waiting");
    let status = view.read_with(cx, |this, _| this.terminal_status());
    assert_eq!(status, Refusal::Unanswered.reason());
}
