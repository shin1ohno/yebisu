//! The app's Background grace and the forwards: a return after a grace
//! that may have run out unseen (`Forwards::reopen`, review 15) closes and
//! opens each forward again on its local port, whether it was running or
//! paused; the grace's end closes them at once (review N3).
use super::*;
#[cfg(not(target_os = "ios"))]
use crate::hosts::mutants::{self, Mutant};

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

/// A paused forward opens once on reopen. Its new worker is held at its
/// connect until `reopen` has returned, so any close `reopen` sent is
/// waiting when it starts to serve; a worker due to close pauses before
/// its first round ends, so a finished round is the sign it was not told
/// to close (it then serves on, so the count is final).
fn resumes_once() -> Result<(), String> {
    let (mut forwards, seen, remote) = listening_forward(Fake::default());
    forwards.background(Instant::now(), || None::<()>);
    poll_until(&mut forwards, |forwards| {
        state(forwards, remote) == Some(State::Paused)
    });
    // The first worker has returned: no round counted from here is its.
    let rounds = Seen::count(&seen.rounds);
    seen.hold_connects.store(true, Ordering::SeqCst);
    forwards.reopen();
    seen.hold_connects.store(false, Ordering::SeqCst);
    poll_until(&mut forwards, |forwards| {
        listening(forwards, remote) && Seen::count(&seen.rounds) > rounds
    });
    match Seen::count(&seen.connects) {
        2 => Ok(()),
        connects => Err(format!(
            "{connects} connects: reopen closed the forward it resumed"
        )),
    }
}

#[test]
fn reopen_resumes_a_paused_forward() {
    assert_eq!(resumes_once(), Ok(()));
}

#[cfg(not(target_os = "ios"))]
#[test]
fn nc_a_reopen_that_closes_the_resumed_forward_fails_the_row() {
    assert_eq!(
        mutants::with(Mutant::ReopenClosesResumed, resumes_once),
        Err("3 connects: reopen closed the forward it resumed".into())
    );
}
