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
