//! A tap on a notification whose connection was given up in between.
use super::*;
use crate::shell::search::tests::{Receipts, connect, requests, terminal, wait};
use gpui::{AppLifecyclePhase as Phase, Entity, TestAppContext, VisualTestContext};

const PANE: &str = "w2:p2";

/// Host A posted that `PANE` finished; then the app went to the background
/// and came back, without a connection yet.
fn returned<'a>(
    cx: &'a mut TestAppContext,
    boot: Option<&str>,
) -> (Entity<Smoke>, Receipts, Instant, &'a mut VisualTestContext) {
    let (view, receipts, cx) = terminal(cx);
    let received = Instant::now();
    view.update(cx, |this, cx| {
        this.notifications.policy.route = Route::System;
        let snapshot = crate::board::snapshot(&this.terminal.live);
        let current = snapshot.map(|s| s.boot_id.clone()).unwrap_or_default();
        let target = TargetContext {
            host: "A".into(),
            herdr: crate::shell::HerdrKind::Herdr1,
            generation: this.terminal.link.generation,
            boot: boot.map_or(current, str::to_owned),
            pane: Some(PANE.into()),
            tab: None,
            workspace: None,
        };
        let tag = "tag".into();
        this.notifications.posted.push_back(Posted {
            tag,
            target,
            received,
            with: Vec::new(),
        });
        this.terminal.reconnect.automatic = false;
        this.lifecycle(Phase::Background, cx);
        this.lifecycle(Phase::Disconnected, cx);
        assert!(!this.terminal.live.connected);
        this.lifecycle(Phase::Active, cx);
    });
    (view, receipts, received, cx)
}

fn tap(view: &Entity<Smoke>, cx: &mut VisualTestContext, at: Instant) -> String {
    view.update(cx, |this, cx| {
        this.open_notification_at("tag", false, at, 30, cx);
        this.notifications.status.clone()
    })
}

fn focuses(receipts: &Receipts) -> usize {
    let all = requests(receipts);
    all.iter()
        .filter(|request| request.contains("pane.focus") && request.contains(PANE))
        .count()
}

#[gpui::test]
fn review_14508582021_a_tap_after_the_return_opens_its_pane(cx: &mut TestAppContext) {
    let (view, _old, received, cx) = returned(cx, None);
    let receipts = connect(&view, cx, "A");
    let status = tap(&view, cx, received + Duration::from_secs(60));
    assert!(!status.contains("Stale"), "{status}");
    assert_eq!(focuses(&receipts), 1);
    // One tap opens one time.
    let status = tap(&view, cx, received + Duration::from_secs(61));
    assert!(status.contains("Stale"), "{status}");
    assert_eq!(focuses(&receipts), 0);
}

#[gpui::test]
fn a_tap_before_the_return_waits_for_it_and_dials_nothing(cx: &mut TestAppContext) {
    let (view, _old, received, cx) = returned(cx, None);
    let generation = view.read_with(cx, |this, _| this.terminal.link.generation);
    let status = tap(&view, cx, received + Duration::from_secs(1));
    assert!(!status.contains("Stale"), "{status}");
    view.read_with(cx, |this, _| {
        assert_eq!(this.terminal.link.generation, generation);
        assert!(!this.setup.busy);
    });
    connect(&view, cx, "A");
    view.update(cx, |this, cx| this.collect_notifications(cx));
    wait(&view, cx, "the pane is opened", |this| {
        let snapshot = crate::board::snapshot(&this.terminal.live);
        snapshot.and_then(|s| s.focused_pane_id.as_deref()) == Some(PANE)
    });
}

#[gpui::test]
fn a_waiting_tap_ends_when_the_person_goes_on(cx: &mut TestAppContext) {
    let (view, _old, received, cx) = returned(cx, None);
    tap(&view, cx, received + Duration::from_secs(1));
    view.update(cx, |this, _| this.note_person());
    let receipts = connect(&view, cx, "A");
    view.update(cx, |this, cx| this.collect_notifications(cx));
    assert_eq!(focuses(&receipts), 0);
}

/// The daemon was started again: its panes are others, whatever their ids.
/// Nor does a tap open anything five minutes after the event.
#[gpui::test]
fn a_tap_never_opens_another_boots_pane_or_an_old_one(cx: &mut TestAppContext) {
    for (boot, seconds) in [(Some("boot-v0"), 60), (None, 301)] {
        let (view, _old, received, cx) = returned(cx, boot);
        let receipts = connect(&view, cx, "A");
        let status = tap(&view, cx, received + Duration::from_secs(seconds));
        assert!(status.contains("Stale"), "{status}");
        assert_eq!(focuses(&receipts), 0);
    }
}

/// A link that is lost while the app is in front keeps its own notification
/// for a later tap, and touches no other host's news.
#[gpui::test]
fn a_lost_link_keeps_its_notification_and_leaves_the_rest(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = terminal(cx);
    let received = Instant::now();
    view.update(cx, |this, cx| {
        this.notifications.policy.route = Route::System;
        let snapshot = crate::board::snapshot(&this.terminal.live);
        let boot = snapshot.map(|s| s.boot_id.clone()).unwrap_or_default();
        let posted = |tag: &str, pane: &str| Posted {
            tag: tag.into(),
            target: TargetContext {
                host: "A".into(),
                herdr: crate::shell::HerdrKind::Herdr1,
                generation: this.terminal.link.generation,
                boot: boot.clone(),
                pane: Some(pane.into()),
                tab: None,
                workspace: None,
            },
            received,
            with: Vec::new(),
        };
        let news = [posted("open", PANE), posted("closed", "w9:p9")];
        this.notifications.posted.extend(news);
        this.collect_notifications(cx);
        let tags = this.notifications.posted.iter().map(|posted| &*posted.tag);
        assert_eq!(tags.collect::<Vec<_>>(), ["open"], "only the closed pane's");
        assert!(!this.notifications.tap_away("closed", received));
        this.terminal.link.generation += 1;
        this.collect_notifications(cx);
        assert!(this.notifications.posted.is_empty());
        assert!(this.notifications.tap_away("open", received));
    });
}

fn posted(at: usize, host: &str) -> Posted {
    let target = TargetContext {
        host: host.into(),
        herdr: crate::shell::HerdrKind::Herdr1,
        generation: 1,
        boot: "b".into(),
        pane: Some(PANE.into()),
        tab: None,
        workspace: None,
    };
    let (tag, received) = (at.to_string(), Instant::now());
    Posted {
        tag,
        target,
        received,
        with: Vec::new(),
    }
}

/// The newest 64 can be tapped after the return; the system forgets the
/// others, because a tap on one of them would open nothing.
#[test]
fn an_old_notification_that_makes_room_leaves_the_system_too() {
    let mut state = State::default();
    let tags = |range: std::ops::Range<usize>| range.map(|at| at.to_string()).collect::<Vec<_>>();
    state.posted.extend((0..40).map(|at| posted(at, "A")));
    state.leave();
    state.posted.extend((40..70).map(|at| posted(at, "A")));
    state.leave();
    assert_eq!(state.away_tags().collect::<Vec<_>>(), tags(6..70));
    assert_eq!(state.withdrawn, tags(0..6));
    assert!(!state.tap_away("5", Instant::now()));
    assert!(state.tap_away("6", Instant::now()));
    // Away, connected or tapped: a deleted host's all go, no other's.
    state.posted.push_back(posted(70, "A"));
    state.posted.push_back(posted(71, "B"));
    state.withdrawn.clear();
    state.forget_host("A");
    state.withdrawn.sort_by_key(|tag| tag.parse::<usize>().ok());
    assert_eq!(state.withdrawn, tags(7..71));
    assert_eq!(state.away.waits(), None);
    assert_eq!(state.posted.len(), 1);
}

/// A tap waits a minute for its host, not longer, and the last tap counts.
#[gpui::test]
fn a_waiting_tap_gives_way_to_the_next_one_and_to_time(cx: &mut TestAppContext) {
    let (view, _old, received, cx) = returned(cx, None);
    view.update(cx, |this, _| {
        let mut other = posted(1, "A");
        let kept = this.notifications.away.first();
        other.target = kept.unwrap_or_else(|| panic!("kept")).target.clone();
        other.target.pane = Some("w1:p1".into());
        let _ = this.notifications.away.keep(other);
    });
    let second = Duration::from_secs(1);
    tap(&view, cx, received + second);
    view.update(cx, |this, cx| {
        this.open_notification_at("1", false, received + second, 30, cx);
        this.open_tapped(received + second * 60, cx);
        assert_eq!(this.notifications.away.waits(), Some("1"));
        this.open_tapped(received + second * 62, cx);
        assert_eq!(this.notifications.away.waits(), None);
        assert!(this.notifications.status.contains("Stale"));
    });
}
