//! The app's Background grace and the forwards: a return after a grace
//! that may have run out unseen (`Forwards::reopen`, review 15) closes and
//! opens each forward again on its local port, whether it was running or
//! paused; the grace's end closes them at once (review N3).
use super::*;

#[test]
fn the_grace_end_closes_a_running_forward_at_once() {
    let (mut forwards, _, remote) = listening_forward(Fake::default());
    let start = Instant::now();
    forwards.background_after(Duration::ZERO, start, || Some(()));
    poll_until(&mut forwards, |forwards| {
        state(forwards, remote) == Some(State::Paused)
    });
    assert!(
        start.elapsed() < PAUSE_GRACE,
        "the forward stayed open for the pause grace after the app's grace"
    );
}

#[test]
fn reopen_opens_a_running_forward_again_on_its_port() {
    let (mut forwards, seen, remote) = listening_forward(Fake::default());
    let port = local(&forwards, remote);
    forwards.reopen();
    poll_until(&mut forwards, |forwards| {
        Seen::count(&seen.connects) == 2 && listening(forwards, remote)
    });
    assert_eq!(local(&forwards, remote), port);
    assert!(accepts(port));
}

#[test]
fn reopen_resumes_a_paused_forward() {
    let (mut forwards, seen, remote) = listening_forward(Fake::default());
    forwards.background(Instant::now(), || None::<()>);
    poll_until(&mut forwards, |forwards| {
        state(forwards, remote) == Some(State::Paused)
    });
    forwards.reopen();
    poll_until(&mut forwards, |forwards| listening(forwards, remote));
    assert_eq!(Seen::count(&seen.connects), 2);
}
