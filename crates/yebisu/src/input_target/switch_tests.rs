//! When a switch the person asked for is over.
use super::super::tests::{live, snapshot};
use super::*;
use sheprd_client::ClientEvent;
use std::sync::Arc;

fn asked(until: Until) -> (Switch, u64, Instant) {
    let now = Instant::now();
    let mut switch = Switch::default();
    let id = switch.ask(until, now);
    (switch, id, now)
}

#[test]
fn a_command_waits_for_the_publication_that_shows_it() {
    let (mut switch, id, now) = asked(Until::Command(4));
    let mut drawn = live();
    drawn.core.answered = 3;
    switch.settle(&drawn, true, now);
    assert_eq!(switch.asked(), Some(id));
    drawn.core.answered = 5;
    switch.settle(&drawn, true, now);
    assert_eq!((switch.asked(), switch.answered()), (None, Some(id)));
}

#[test]
fn a_command_that_did_not_happen_is_no_answer() {
    for (answered, refused, coming, after) in [
        (4, 4, true, Duration::ZERO),
        // The worker stopped.
        (3, 0, false, Duration::ZERO),
        // It never got to it.
        (3, 0, true, COMMAND),
    ] {
        let (mut switch, _, now) = asked(Until::Command(4));
        let mut drawn = live();
        drawn.core.published = true;
        drawn.core.answered = answered;
        drawn.core.refused = refused;
        switch.settle(&drawn, coming, now + after);
        assert_eq!((switch.asked(), switch.answered()), (None, None));
    }
}

#[test]
fn another_host_answers_with_the_first_terminal_it_names() {
    let (mut switch, id, now) = asked(Until::Frame);
    // Dialing, then connected without a snapshot.
    let mut drawn = Live::default();
    switch.settle(&drawn, true, now);
    drawn.connected = true;
    switch.settle(&drawn, true, now + Duration::from_secs(60));
    assert_eq!(switch.asked(), Some(id));
    // The terminal is known before its frame.
    drawn.apply(ClientEvent::Snapshot(Arc::new(snapshot())));
    switch.settle(&drawn, true, now);
    assert_eq!((switch.asked(), switch.answered()), (None, Some(id)));

    for (connected, published, coming) in [(false, false, false), (true, true, true)] {
        // The dial failed; a Herdr 2 space without tabs.
        let (mut switch, _, now) = asked(Until::Frame);
        let mut drawn = Live::default();
        drawn.connected = connected;
        drawn.core.published = published;
        switch.settle(&drawn, coming, now);
        assert_eq!((switch.asked(), switch.answered()), (None, None));
    }
}

#[test]
fn a_lost_connection_ends_its_requests_and_not_a_change_of_host() {
    for (until, ends) in [
        (Until::Projection, true),
        (Until::Command(1), true),
        (Until::Frame, false),
    ] {
        let (mut switch, id, _) = asked(until);
        switch.disconnected();
        assert_eq!(switch.asked(), (!ends).then_some(id), "{until:?}");
        assert_eq!(switch.answered(), None);
    }
}
