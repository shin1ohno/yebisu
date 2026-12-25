//! A command its worker's full queue refused is sent again by the event
//! loop's timer: the worker says nothing when it reads its queue.
use super::*;
use crate::event_loop::tests::{driven, elapse, until};
use gpui::TestAppContext;

#[gpui::test]
fn a_refused_command_is_sent_again_without_a_poll(cx: &mut TestAppContext) {
    let view = driven(cx);
    let (forwards, seen) = forwards(Fake::default());
    let remote = free_port();
    view.update(cx, |this, cx| {
        this.setup.hosts = vec![HOST.into()];
        this.forwards = forwards;
        ok(this.forwards.start(HOST, port(remote)));
        cx.notify();
    });
    until(&view, cx, "the worker's report", |this| {
        listening(&this.forwards, remote)
    });
    // Holds the serving worker in its next `wait_end`, off its queue of four.
    let held = seen.end.lock().unwrap_or_else(PoisonError::into_inner);
    let round = Seen::count(&seen.rounds);
    until(&view, cx, "the worker is held", |_| {
        Seen::count(&seen.rounds) > round
    });
    view.update(cx, |this, cx| {
        for forward in &mut this.forwards.entries {
            if let Some(worker) = &mut forward.worker {
                (0..5).for_each(|_| worker.send(Command::CancelPause));
            }
        }
        assert!(this.forwards.resends(), "the queue took all five");
        cx.notify();
    });
    elapse(cx, RESEND * 2);
    assert!(view.read_with(cx, |this, _| this.forwards.resends()));
    drop(held);
    elapse(cx, RESEND * 3);
    view.read_with(cx, |this, _| {
        assert!(!this.forwards.resends(), "never sent again");
        assert_eq!(this.forwards_deadline(Instant::now()), None);
    });
}
