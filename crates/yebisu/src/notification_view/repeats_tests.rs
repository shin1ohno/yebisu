//! One event of a machine that is connected under two saved addresses.
use super::*;
use crate::hosts::pin_support::{K1, K2, accounts};

/// herdr-app#1987: `HOST` and `other` connected, each telling the same event
/// of a daemon with the same boot ID. `one` says whether they are one account.
fn told_by_two(this: &mut Smoke, other: &str, one: bool) {
    let theirs = if one { K1 } else { K2 };
    this.setup.accounts =
        accounts(&[(HOST, K1), (other, theirs)]).unwrap_or_else(|error| panic!("pins: {error}"));
    this.notifications.policy.route = Route::Toast;
    this.notifications.policy.sound = false;
    let aged = Instant::now()
        .checked_sub(Duration::from_secs(2))
        .unwrap_or_else(|| panic!("clock too young for the fixture"));
    let mut hidden = TerminalView::default();
    hidden.reconnect.target = other.into();
    this.board.hidden.insert(other.into(), hidden);
    this.terminal.reconnect.target = HOST.into();
    this.terminal.link = Default::default();
    for view in this.board.terminals_mut(&mut this.terminal) {
        let live = ready_live();
        let event = Event::capture(&live, semantic(&live), aged)
            .unwrap_or_else(|error| panic!("capture: {error:?}"));
        *view.link.inbox.lock().unwrap_or_else(|e| e.into_inner()) = live;
        view.live.notifications.pending.push_back(event);
    }
}

fn told(this: &Smoke) -> Vec<&str> {
    let posted = this.notifications.posted.iter();
    posted.map(|posted| posted.target.host.as_str()).collect()
}

const OTHER: &str = "fixture@198.51.100.10:2222";

#[gpui::test]
fn issue_1987_one_event_over_two_addresses_is_told_once(cx: &mut TestAppContext) {
    let view = cx.new(Smoke::new);
    view.update(cx, |this, cx| {
        told_by_two(this, OTHER, true);
        this.collect_notifications(cx);
        assert_eq!(told(this), [HOST]);
        // The same agent finishes again: told again, once.
        told_by_two(this, OTHER, true);
        this.collect_notifications(cx);
        assert_eq!(told(this), [HOST, HOST]);
    });
}

#[gpui::test]
fn issue_1987_another_host_cannot_silence_an_event_by_repeating_it(cx: &mut TestAppContext) {
    let view = cx.new(Smoke::new);
    view.update(cx, |this, cx| {
        told_by_two(this, OTHER, false);
        this.collect_notifications(cx);
        let mut told = told(this);
        told.sort_unstable();
        assert_eq!(told, [OTHER, HOST]);
    });
}

#[gpui::test]
fn issue_1987_an_event_whose_connection_ends_is_told_by_the_other(cx: &mut TestAppContext) {
    let view = cx.new(Smoke::new);
    view.update(cx, |this, cx| {
        told_by_two(this, OTHER, true);
        let inbox = this.terminal.link.inbox.clone();
        inbox.lock().unwrap_or_else(|e| e.into_inner()).connected = false;
        this.collect_notifications(cx);
        this.collect_notifications(cx);
        assert_eq!(told(this), [OTHER]);
    });
}

/// Other hosts tell more events than the memory holds: the copy of this one is
/// still known.
#[test]
fn issue_1987_many_events_of_other_hosts_make_no_event_told_twice() {
    const NOISY: &str = "x@203.0.113.1:22";
    const NOISY_TOO: &str = "x@203.0.113.2:22";
    const ALONE: &str = "y@203.0.113.3:22";
    let saved = [(HOST, K1), (OTHER, K1), (NOISY, K2), (NOISY_TOO, K2)];
    let accounts = accounts(&saved).unwrap_or_else(|error| panic!("pins: {error}"));
    let live = ready_live();
    let now = Instant::now();
    let event = Event::capture(&live, semantic(&live), now)
        .unwrap_or_else(|error| panic!("capture: {error:?}"));
    let mut repeats = crate::notification_view::repeats::Repeats::default();
    let mut tell = |host: &str| {
        let target = event.context(host.into(), crate::shell::HerdrKind::Herdr1, 1);
        repeats
            .first(event.clone(), target, (&accounts, Some(u64::MAX)), now)
            .is_some()
    };
    assert!(tell(HOST));
    assert!(!tell(OTHER));
    assert!(tell(HOST), "it finished again");
    for _ in 0..2 * notifications::LIMIT {
        assert!(tell(NOISY) && !tell(NOISY_TOO) && tell(ALONE));
    }
    assert!(!tell(OTHER), "told twice");
    let target = event.context(HOST.into(), crate::shell::HerdrKind::Herdr1, 1);
    let mut spares = 0;
    while repeats.spare(&event, &target, &accounts).is_some() {
        spares += 1;
    }
    assert_eq!(spares, 2, "another host pushed a spare out");
}

/// A link that was dialed with the keys of another machine keeps its events
/// to itself.
#[test]
fn issue_1987_a_link_of_an_older_trust_silences_nothing() {
    let accounts = accounts(&[(HOST, K1), (OTHER, K1)]).unwrap_or_else(|e| panic!("{e}"));
    let (live, now) = (ready_live(), Instant::now());
    let event = Event::capture(&live, semantic(&live), now).unwrap_or_else(|e| panic!("{e:?}"));
    let mut repeats = crate::notification_view::repeats::Repeats::default();
    let mut told = |host: &str, dialed| {
        let from = event.context(host.into(), crate::shell::HerdrKind::Herdr1, 1);
        let first = repeats.first(event.clone(), from, (&accounts, dialed), now);
        first.is_some()
    };
    assert!(told(OTHER, None) && told(HOST, Some(u64::MAX)));
    assert!(!told(OTHER, Some(u64::MAX)));
}
