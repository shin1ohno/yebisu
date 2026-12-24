//! A read of the host's key settings that never answers ends at its deadline.
use super::*;
use crate::event_loop::tests::{SOON, driven, elapse};
use gpui::TestAppContext;

#[gpui::test]
fn a_read_that_never_answers_times_out_without_a_poll(cx: &mut TestAppContext) {
    let view = driven(cx);
    let (_send, receive) = mpsc::sync_channel(1);
    let stop = Arc::new(AtomicBool::new(false));
    view.update(cx, |this, cx| {
        this.select_host("deadline-keys");
        this.terminal.live.connected = true;
        this.actions.herdr_prefix = true;
        let keys = &mut this.actions.host_keys;
        keys.connection = Some(Connection {
            inbox: Arc::downgrade(&this.terminal.link.inbox),
            target: this.terminal.reconnect.target.clone(),
        });
        keys.pending = Some(Pending {
            deadline: Instant::now() + SOON,
            stop: stop.clone(),
            receive,
        });
        cx.notify();
    });
    cx.run_until_parked();
    assert!(view.read_with(cx, |this, _| this.actions.host_keys.result.is_none()));
    elapse(cx, SOON * 2);
    view.read_with(cx, |this, _| {
        assert_eq!(
            this.actions.host_keys.result.as_ref().map(Result::is_err),
            Some(true),
            "the read never timed out"
        );
        assert_eq!(this.actions.host_keys.deadline(), None);
    });
    assert!(stop.load(Ordering::Acquire), "the read was not cancelled");
}

#[gpui::test]
fn a_finished_read_is_taken_by_its_own_wake(cx: &mut TestAppContext) {
    let view = driven(cx);
    view.update(cx, |this, cx| {
        this.select_host("deadline-keys");
        this.terminal.live.connected = true;
        this.actions.herdr_prefix = true;
        cx.notify();
    });
    crate::event_loop::tests::until(&view, cx, "the read's result", |this| {
        this.actions.host_keys.result.is_some() && this.actions.host_keys.pending.is_none()
    });
}
