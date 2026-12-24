//! The redial's waits, kept by the event loop's timer alone.
use super::*;
use crate::{
    event_loop::tests::{SOON, ago, driven, elapse, until},
    mock_peer,
    shell::HerdrKind,
};
use gpui::{Entity, TestAppContext};

const HOST: &str = "redial-deadline";

fn client() -> sheprd_client::Client {
    mock_peer::connect().unwrap_or_else(|e| panic!("peer: {e}"))
}

/// A connected Herdr 1 view, its pollers run by the event loop.
fn connected(cx: &mut TestAppContext) -> Entity<Smoke> {
    let view = driven(cx);
    view.update(cx, |this, cx| {
        this.redial.enabled = true;
        this.select_host_kind(HOST, HerdrKind::Herdr1);
        this.terminal.test_client = Some(client());
        this.start_herdr1_connection(HOST.into(), cx);
    });
    until(&view, cx, "the first connection", |this| {
        this.terminal.live.connected
    });
    view
}

#[gpui::test]
fn a_lost_link_is_dialed_again_when_its_wait_is_over(cx: &mut TestAppContext) {
    let view = connected(cx);
    view.update(cx, |this, _| {
        this.terminal.test_client = Some(client());
        if let Some(handle) = this.terminal.link.handle.as_ref() {
            handle.disconnect();
        }
    });
    // The reader's end schedules the dial; its wait is then cut short.
    until(&view, cx, "the end of the link", |this| {
        this.terminal.redial.next_at.is_some()
    });
    view.update(cx, |this, cx| {
        assert!(this.terminal.test_client.is_some(), "dialed at once");
        this.terminal.redial.next_at = Some(Instant::now() + SOON);
        cx.notify();
    });
    elapse(cx, SOON * 2);
    assert!(
        view.read_with(cx, |this, _| this.terminal.test_client.is_none()),
        "not dialed when its wait was over"
    );
    until(&view, cx, "the second connection", |this| {
        this.terminal.live.connected && !this.terminal.link.drained.load(Ordering::Acquire)
    });
}

#[gpui::test]
fn thirty_connected_seconds_clear_the_attempts_when_they_are_over(cx: &mut TestAppContext) {
    let view = connected(cx);
    view.update(cx, |this, cx| {
        this.terminal.redial = Redial {
            attempts: 3,
            next_at: None,
            connected_since: Some(ago(SETTLED - SOON)),
        };
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(
        view.read_with(cx, |this, _| this.terminal.redial.attempts),
        3
    );
    elapse(cx, SOON * 2);
    assert_eq!(
        view.read_with(cx, |this, _| this.terminal.redial.attempts),
        0
    );
    // Then nothing is due any more.
    assert_eq!(
        view.read_with(cx, |this, _| this.core_redial_deadline()),
        None
    );
}

#[gpui::test]
fn a_view_that_gave_up_asks_for_no_pass(cx: &mut TestAppContext) {
    let view = connected(cx);
    view.update(cx, |this, _| {
        this.terminal.redial.attempts = GIVE_UP;
        if let Some(handle) = this.terminal.link.handle.as_ref() {
            handle.disconnect();
        }
    });
    until(&view, cx, "the end of the link", |this| {
        this.terminal.link.drained.load(Ordering::Acquire)
    });
    assert_eq!(
        view.read_with(cx, |this, _| this.core_redial_deadline()),
        None
    );
    crate::event_loop::tests::rests(&view, cx);
}
