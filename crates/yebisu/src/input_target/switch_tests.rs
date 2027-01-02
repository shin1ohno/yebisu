//! When a switch the person asked for is over, and where it led.
use super::super::tests::{live, pane, snapshot};
use super::*;
use sheprd_client::ClientEvent;
use std::sync::Arc;

const G: u64 = 5;

fn asked(until: Until) -> (Switch, u64, Instant) {
    let now = Instant::now();
    let mut switch = Switch::default();
    let id = switch.ask(until, now);
    (switch, id, now)
}

/// A Herdr 2 state that answers up to `answered`; `led` as the worker noted.
fn state(answered: u64, led: &[(u64, &str)]) -> Live {
    let mut live = live();
    live.core.published = true;
    live.core.answered = answered;
    live.core.led = Arc::new(led.iter().map(|(of, id)| (*of, (*id).to_owned())).collect());
    live
}

fn left(switch: &Switch) -> Vec<u64> {
    switch.waits().collect()
}

#[test]
fn a_command_is_answered_with_the_terminal_it_led_to() {
    let (mut switch, id, now) = asked(Until::Command(4));
    switch.settle(&state(3, &[(3, "t3")]), G, true, now);
    assert_eq!((left(&switch), switch.answers()), (vec![id], &[][..]));
    // The state that showed it was replaced by a newer one.
    switch.settle(&state(5, &[(4, "t4"), (5, "t5")]), G, true, now);
    assert_eq!(switch.asked(), None);
    assert_eq!(switch.answers(), [(id, pane(G, "t4"))]);
    switch.forget_answers();
    assert_eq!(switch.answers(), []);
}

#[test]
fn each_of_two_switches_keeps_its_own_answer() {
    let (mut switch, first, now) = asked(Until::Command(4));
    let second = switch.ask(Until::Command(5), now);
    assert_eq!(
        (switch.asked(), left(&switch)),
        (Some(second), vec![first, second])
    );
    switch.settle(&state(4, &[(4, "t4")]), G, true, now);
    assert_eq!(
        (switch.asked(), left(&switch)),
        (Some(second), vec![second])
    );
    assert_eq!(switch.answers(), [(first, pane(G, "t4"))]);
    // Another host under both: it is asked for on another connection.
    let host = switch.ask(Until::Frame, now);
    switch.disconnected();
    assert_eq!((switch.asked(), left(&switch)), (Some(host), vec![host]));
}

#[test]
fn a_command_that_did_not_happen_is_no_answer() {
    for (shown, coming, after) in [
        (state(4, &[(3, "t3")]), true, Duration::ZERO),
        // The worker stopped.
        (state(3, &[]), false, Duration::ZERO),
        // It never got to it.
        (state(3, &[]), true, COMMAND),
    ] {
        let (mut switch, _, now) = asked(Until::Command(4));
        switch.settle(&shown, G, coming, now + after);
        assert_eq!((left(&switch), switch.answers()), (vec![], &[][..]));
    }
}

#[test]
fn another_host_answers_with_the_first_terminal_it_names() {
    let (mut switch, id, now) = asked(Until::Frame);
    // Dialing, then connected without a snapshot.
    let mut drawn = Live::default();
    switch.settle(&drawn, G, true, now);
    drawn.connected = true;
    switch.settle(&drawn, G, true, now + Duration::from_secs(60));
    assert_eq!(switch.asked(), Some(id));
    // The terminal is known before its frame.
    drawn.apply(ClientEvent::Snapshot(Arc::new(snapshot())));
    switch.settle(&drawn, G, true, now);
    assert_eq!(switch.asked(), None);
    assert_eq!(switch.answers(), [(id, pane(G, "w1:p1"))]);

    for (connected, published, coming) in [(false, false, false), (true, true, true)] {
        // The dial failed; a Herdr 2 space without tabs.
        let (mut switch, _, now) = asked(Until::Frame);
        let mut drawn = Live::default();
        drawn.connected = connected;
        drawn.core.published = published;
        switch.settle(&drawn, G, coming, now);
        assert_eq!((left(&switch), switch.answers()), (vec![], &[][..]));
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
        assert_eq!(switch.answers(), []);
    }
}

/// A request that waits for the reader (`kept.rs`) is asked for already. What
/// is typed for it is for the answer of what is sent in the end.
#[test]
fn a_request_that_was_not_sent_yet_keeps_its_place() {
    let (mut switch, id, now) = asked(Until::Sent);
    let later = now + Duration::from_secs(60);
    switch.settle(&live(), G, true, later);
    assert_eq!(switch.asked(), Some(id), "as long as it takes");
    assert!(!switch.awaits_projection());
    assert_eq!(switch.ask(Until::Projection, later), id);
    assert!(switch.awaits_projection() && !switch.projection_expired(later));
    assert!(switch.projection_expired(later + PROJECTION));
    switch.end_projection(Some(pane(G, "p2")));
    assert_eq!(switch.answers(), [(id, pane(G, "p2"))]);

    // It is not sent after all, or its connection is gone.
    let unsent = switch.ask(Until::Sent, later);
    switch.end_unsent(id, None);
    assert_eq!(switch.asked(), Some(unsent), "the end of an older one");
    switch.end_unsent(unsent, None);
    assert_eq!((switch.asked(), switch.answers().len()), (None, 1));
    switch.ask(Until::Sent, later);
    switch.disconnected();
    assert_eq!(switch.asked(), None);
}

/// A tapped notification of another host: its view answers what was asked for
/// at the one shown. A Herdr 2 command given there meanwhile is one of its own.
#[test]
fn a_request_that_waits_goes_on_in_the_view_it_leads_to() {
    let (mut shown, id, now) = asked(Until::Sent);
    let command = shown.ask(Until::Command(4), now);
    assert_eq!(left(&shown), [id, command]);
    let mut other = Switch::default();
    let host = other.ask(Until::Frame, now);
    other.resume(shown.take_unsent());
    assert_eq!(
        (left(&shown), left(&other)),
        (vec![command], vec![host, id])
    );
    assert_eq!(other.ask(Until::Projection, now), id);
    other.end_projection(Some(pane(G, "p2")));
    assert_eq!(other.answers(), [(id, pane(G, "p2"))]);
}
