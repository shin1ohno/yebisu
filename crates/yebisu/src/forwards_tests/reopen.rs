//! A return after a Background grace that may have run out unseen
//! (`Forwards::reopen`, review 15): each forward closes and opens again on
//! its local port, whether it was running or paused.
use super::*;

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
