//! One machine that is connected under two saved addresses (herdr-app#1987).
use super::*;
use crate::{
    hosts::pin_support::{K1, K2, accounts},
    notifications::Route,
};

const LAN: &str = "me@192.0.2.10:22";
const WAN: &str = "me@198.51.100.10:2222";
const LAN_ROW: &str = "sidebar-agent-me@192.0.2.10:22-w1:p1";
const WAN_ROW: &str = "sidebar-agent-me@198.51.100.10:2222-w1:p1";

/// The Inbox with both addresses saved; `other` is the key pinned for `WAN`.
fn saved<'a>(
    cx: &'a mut TestAppContext,
    other: &str,
) -> (Entity<Smoke>, &'a mut VisualTestContext) {
    let (view, cx) = window(cx, 1200.);
    view.update(cx, |this, _| {
        this.setup.hosts = vec![LAN.into(), WAN.into()];
        this.setup.accounts =
            accounts(&[(LAN, K1), (WAN, other)]).unwrap_or_else(|error| panic!("{error}"));
        this.notifications.policy.route = Route::Toast;
    });
    show_inbox(&view, cx);
    (view, cx)
}

fn both(view: &Entity<Smoke>, cx: &mut VisualTestContext, status: AgentStatus, seq: u64) {
    for host in [WAN, LAN] {
        says(view, cx, host, &[agent("w1:p1", "One", status, seq)]);
    }
}

/// The link of `host` ends or is back; one timer tick follows.
fn link(view: &Entity<Smoke>, cx: &mut VisualTestContext, host: &str, connected: bool) {
    view.update(cx, |this, cx| {
        let hidden = this.board.hidden.get_mut(host);
        let hidden = hidden.unwrap_or_else(|| panic!("{host}"));
        hidden.note_listed();
        hidden.live.connected = connected;
        this.note_inbox_update();
        this.poll_inbox(cx);
    });
    cx.run_until_parked();
}

fn banners(cx: &mut VisualTestContext) -> usize {
    painted(cx, &["inbox-banner-0", "inbox-banner-1"]).len()
}

#[gpui::test]
fn issue_1987_the_inbox_lists_an_agent_once_and_opens_it_over_the_right_route(
    cx: &mut TestAppContext,
) {
    let (view, cx) = saved(cx, K1);
    both(&view, cx, AgentStatus::Working, 1);
    assert_eq!(painted(cx, &[LAN_ROW, WAN_ROW]), [LAN_ROW]);
    both(&view, cx, AgentStatus::Done, 2);
    assert_eq!(rows(&view, cx), ["Done: One*"]);
    assert_eq!(banners(cx), 1, "one finish");
    view.read_with(cx, |this, _| {
        assert_eq!(this.inbox_unread(), 1);
        // Neither route's own event gets an unnamed toast beside the banner.
        assert!(this.inbox_tells_of(LAN, "w1:p1") && this.inbox_tells_of(WAN, "w1:p1"));
    });
    // The banner outlives its route: a tap opens the agent over the other.
    link(&view, cx, LAN, false);
    assert_eq!(painted(cx, &[LAN_ROW, WAN_ROW]), [WAN_ROW]);
    assert_eq!(
        (rows(&view, cx), banners(cx)),
        (vec!["Done: One*".into()], 1)
    );
    tap(cx, WAN_ROW);
    view.read_with(cx, |this, _| {
        assert_eq!(this.terminal.reconnect.target, WAN)
    });
}

#[gpui::test]
fn issue_1987_an_agent_read_over_one_address_is_read_over_the_other(cx: &mut TestAppContext) {
    let (view, cx) = saved(cx, K1);
    both(&view, cx, AgentStatus::Done, 2);
    view.update(cx, |this, cx| {
        let row = this.inbox_sections()[0].1[0].clone();
        assert!(row.unread);
        let effects = this.shell.inbox.model.mark_read(&row.key);
        this.run_inbox_effects(effects, cx);
    });
    assert_eq!(rows(&view, cx), ["Idle: One"]);
    for (host, back) in [(LAN, false), (LAN, true), (WAN, false), (WAN, true)] {
        link(&view, cx, host, back);
        assert_eq!(rows(&view, cx), ["Idle: One"], "{host} {back}");
        view.read_with(cx, |this, _| {
            assert_eq!(this.shell.inbox.model.marks().iter().count(), 1);
        });
    }
}

/// The person deletes the address that leads; the machine stays saved.
#[gpui::test]
fn issue_1987_deleting_one_address_forgets_nothing_that_was_read(cx: &mut TestAppContext) {
    let (view, cx) = saved(cx, K1);
    for host in [WAN, LAN] {
        let two = [
            agent("w1:p1", "One", AgentStatus::Done, 2),
            agent("w1:p2", "Two", AgentStatus::Working, 3),
        ];
        says(&view, cx, host, &two);
    }
    view.update(cx, |this, cx| {
        let key = super::super::feed::daemon_key(LAN, "w1:p1");
        let effects = this.shell.inbox.model.mark_read(&key);
        this.run_inbox_effects(effects, cx);
        this.forget_host_connections(LAN, cx);
        this.setup.hosts = vec![WAN.into()];
        this.poll_inbox(cx);
        let marks = this.shell.inbox.model.marks().iter();
        let hosts = marks.map(|mark| mark.key.host.as_str()).collect::<Vec<_>>();
        assert_eq!(hosts, [WAN]);
    });
    assert_eq!(rows(&view, cx), ["Working: Two", "Idle: One"]);
}

#[gpui::test]
fn issue_1987_a_host_with_another_key_keeps_its_own_agents(cx: &mut TestAppContext) {
    let (view, cx) = saved(cx, K2);
    both(&view, cx, AgentStatus::Done, 2);
    assert_eq!(rows(&view, cx), ["Done: One*", "Done: One*"]);
    assert_eq!(painted(cx, &[LAN_ROW, WAN_ROW]).len(), 2);
}
