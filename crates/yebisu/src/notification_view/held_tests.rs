//! What happens to an alert between its event and the moment it is told:
//! the agent ends, another pane closes, the host reconnects, a setting
//! changes.
use super::{issue_tests::*, *};
use crate::notifications::{Corner, Inbox};
use gpui::{Entity, TestAppContext, VisualTestContext};
use sheprd_client::protocol::SemanticNotificationSound as Sound;

const NEEDS: Option<&str> = Some("Agent needs attention");

/// A window whose host lists `panes`, all waiting, with a delay of 30 s.
fn waiting<'a>(
    cx: &'a mut TestAppContext,
    panes: &[&str],
) -> (Entity<Smoke>, &'a mut VisualTestContext) {
    let (view, cx) = window(cx);
    lists(&view, cx, panes, AgentStatus::Blocked);
    view.update(cx, |this, _| {
        this.notifications.policy.route = Route::Toast;
        this.notifications.policy.blocked_delay = 30;
    });
    (view, cx)
}

fn drawn(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, |this, _| this.notifications.visible_status().to_owned())
}

/// A finished agent's pane closes: its toast goes, without a word over the
/// terminal, and another agent's held alert still comes.
#[gpui::test]
fn a_closed_pane_takes_back_only_its_own_news(cx: &mut TestAppContext) {
    let (view, cx) = waiting(cx, &["w1:p1", "w1:p2"]);
    view.update(cx, |this, _| this.notifications.policy.sound = false);
    deliver(&view, cx, from("w1:p1", Kind::NeedsAttention));
    deliver(&view, cx, from("w1:p2", Kind::Finished));
    assert_eq!(titles(&view, cx).as_deref(), Some("Agent finished"));
    lists(&view, cx, &["w1:p1"], AgentStatus::Blocked);
    pass(&view, cx, Duration::from_secs(1));
    assert_eq!(titles(&view, cx), None);
    assert_eq!(drawn(&view, cx), "", "a closed pane is no failure");
    pass(&view, cx, Duration::from_secs(29));
    assert_eq!(titles(&view, cx).as_deref(), NEEDS);
}

/// The same for the system's notifications: the other pane's stays.
#[gpui::test]
fn a_closed_pane_leaves_the_other_notifications(cx: &mut TestAppContext) {
    let (view, cx) = window(cx);
    lists(&view, cx, &["w1:p1", "w1:p2"], AgentStatus::Done);
    view.update(cx, |this, _| {
        this.notifications.policy.route = Route::System
    });
    deliver(&view, cx, from("w1:p1", Kind::Finished));
    deliver(&view, cx, from("w1:p2", Kind::Finished));
    lists(&view, cx, &["w1:p2"], AgentStatus::Done);
    pass(&view, cx, Duration::ZERO);
    view.read_with(cx, |this, _| {
        let posted = this.notifications.posted.iter();
        let panes = posted.filter_map(|posted| posted.target.pane.as_deref());
        assert_eq!(panes.collect::<Vec<_>>(), ["w1:p2"]);
    });
}

/// An agent that ended while its alert was held does not wait any more,
/// whether its pane is still there or not.
#[gpui::test]
fn a_held_alert_ends_with_its_agent(cx: &mut TestAppContext) {
    for pane_stays in [true, false] {
        let (view, cx) = waiting(cx, &["w1:p1", "w1:p2"]);
        deliver(&view, cx, from("w1:p1", Kind::NeedsAttention));
        lists(&view, cx, &["w1:p2"], AgentStatus::Blocked);
        if pane_stays {
            view.update(cx, |this, _| {
                let live = &mut this.terminal.live;
                let snapshot = live.snapshot.as_deref().cloned();
                let mut snapshot = snapshot.unwrap_or_else(|| panic!("fixture"));
                let mut pane = snapshot.panes[0].clone();
                pane.pane_id = "w1:p1".into();
                snapshot.panes.push(pane);
                live.snapshot = Some(std::sync::Arc::new(snapshot));
                let live = live.clone();
                let inbox = this.terminal.link.inbox.clone();
                *inbox.lock().unwrap_or_else(|e| e.into_inner()) = live;
            });
        }
        pass(&view, cx, Duration::from_secs(30));
        assert_eq!(titles(&view, cx), None, "{pane_stays}");
        assert_eq!(drawn(&view, cx), "", "{pane_stays}");
    }
}

/// The connection was replaced while the alert was held; the daemon and the
/// waiting agent are the same. Another daemon's agent is another one.
#[gpui::test]
fn a_held_alert_survives_a_reconnect_to_the_same_daemon(cx: &mut TestAppContext) {
    for same in [true, false] {
        let (view, cx) = waiting(cx, &["w1:p1"]);
        deliver(&view, cx, from("w1:p1", Kind::NeedsAttention));
        view.update(cx, |this, _| {
            this.terminal.link.generation += 1;
            if !same {
                for (event, target) in &mut this.notifications.waiting {
                    event.boot = "before".into();
                    target.boot = "before".into();
                }
            }
        });
        pass(&view, cx, Duration::from_secs(30));
        let told = titles(&view, cx);
        assert_eq!(told.as_deref(), NEEDS.filter(|_| same));
    }
}

/// Another volume or corner does not lose an alert that is held; Mute does.
#[gpui::test]
fn a_held_alert_survives_a_change_of_another_setting(cx: &mut TestAppContext) {
    type Change = fn(&mut Policy);
    let changes: [(Change, bool); 3] = [
        (|policy| policy.volume = 75, true),
        (|policy| policy.corner = Corner::TopLeft, true),
        (|policy| policy.muted = true, false),
    ];
    for (change, told) in changes {
        let (view, cx) = waiting(cx, &["w1:p1"]);
        deliver(&view, cx, from("w1:p1", Kind::NeedsAttention));
        view.update(cx, |this, _| {
            let mut policy = this.notifications.policy.clone();
            change(&mut policy);
            this.notifications.set_policy(policy);
        });
        pass(&view, cx, Duration::from_secs(30));
        assert_eq!(titles(&view, cx).as_deref(), NEEDS.filter(|_| told));
    }
}

/// An alert that was dropped before its time made no sound, so the next one
/// of the same agent has one.
#[gpui::test]
fn a_chime_nobody_heard_silences_no_later_one(cx: &mut TestAppContext) {
    let (view, cx) = waiting(cx, &["w1:p1"]);
    let mut reader = Inbox::default();
    let mut arrive = |cx: &mut VisualTestContext, after: u64| {
        let mut event = from("w1:p1", Kind::NeedsAttention);
        event.received += Duration::from_secs(after);
        let at = event.received;
        reader.push(Ok(event), at);
        for event in reader.pending.drain(..) {
            deliver(&view, cx, event);
        }
    };
    arrive(cx, 0);
    lists(&view, cx, &["w1:p1"], AgentStatus::Working);
    pass(&view, cx, Duration::from_secs(5));
    view.read_with(cx, |this, _| assert!(this.notifications.waiting.is_empty()));
    lists(&view, cx, &["w1:p1"], AgentStatus::Blocked);
    arrive(cx, 10);
    pass(&view, cx, Duration::from_secs(40));
    assert_eq!(titles(&view, cx).as_deref(), NEEDS);
    view.read_with(cx, |this, _| {
        assert!(this.notifications.sounds_for().is_some(), "it is silent");
    });
}

/// The same agent for the same reason: the second toast has no sound.
#[gpui::test]
fn review_7773661454_the_second_toast_is_silent(cx: &mut TestAppContext) {
    let (view, cx) = window(cx);
    lists(&view, cx, &["w1:p1", "w1:p2"], AgentStatus::Done);
    view.update(cx, |this, _| this.notifications.policy.route = Route::Toast);
    let sounds = |cx: &mut VisualTestContext, pane: &str| {
        view.update(cx, |this, _| {
            this.notifications.sound_context = None;
            // Not one of a burst.
            this.notifications.joins.clear();
        });
        let event = Event {
            sound: Some(Sound::Done),
            ..from(pane, Kind::Finished)
        };
        deliver(&view, cx, event);
        view.read_with(cx, |this, _| this.notifications.sounds_for().is_some())
    };
    let heard = ["w1:p1", "w1:p1", "w1:p2"].map(|pane| sounds(cx, pane));
    assert_eq!(heard, [true, false, true]);
}

/// Two agents share one notification, and the pane of the newer one closes:
/// the other one's news stays, and a tap leads to it.
#[gpui::test]
fn a_joined_notification_stays_for_the_agents_that_are_left(cx: &mut TestAppContext) {
    for route in [Route::System, Route::Toast] {
        for kind in [Kind::Finished, Kind::NeedsAttention] {
            let status = match kind {
                Kind::Finished => AgentStatus::Done,
                _ => AgentStatus::Blocked,
            };
            let (view, cx) = window(cx);
            lists(&view, cx, &["w1:p1", "w1:p2"], status);
            view.update(cx, |this, _| this.notifications.policy.route = route);
            deliver(&view, cx, from("w1:p1", kind));
            deliver(&view, cx, from("w1:p2", kind));
            let newest = |cx: &mut VisualTestContext| {
                view.read_with(cx, |this, _| {
                    let posted = this.notifications.posted.back();
                    posted.map(|posted| (posted.tag.clone(), posted.target.pane.clone()))
                })
            };
            let joined = newest(cx).unwrap_or_else(|| panic!("posted"));
            assert_eq!(joined.1.as_deref(), Some("w1:p2"));
            lists(&view, cx, &["w1:p1"], status);
            pass(&view, cx, Duration::ZERO);
            assert_eq!(newest(cx), Some((joined.0, Some("w1:p1".into()))));
            let drawn = titles(&view, cx).is_some();
            assert_eq!(drawn, route == Route::Toast, "{kind:?}");
            // The last one's pane closes too: nothing is left to tell.
            lists(&view, cx, &[], status);
            pass(&view, cx, Duration::ZERO);
            assert_eq!(newest(cx), None);
            assert_eq!(titles(&view, cx), None);
        }
    }
}

/// The one that is left works again: the news of it was false.
#[gpui::test]
fn a_joined_finish_is_taken_back_for_the_agent_that_is_left(cx: &mut TestAppContext) {
    let (view, cx) = window(cx);
    lists(&view, cx, &["w1:p1", "w1:p2"], AgentStatus::Done);
    view.update(cx, |this, _| this.notifications.policy.route = Route::Toast);
    deliver(&view, cx, from("w1:p1", Kind::Finished));
    deliver(&view, cx, from("w1:p2", Kind::Finished));
    lists(&view, cx, &["w1:p1"], AgentStatus::Done);
    pass(&view, cx, Duration::ZERO);
    assert!(titles(&view, cx).is_some());
    lists(&view, cx, &["w1:p1"], AgentStatus::Working);
    pass(&view, cx, Duration::ZERO);
    assert_eq!(titles(&view, cx), None);
}

/// A closed pane's notification that waits for its turn is not posted, and
/// the sound that plays for another agent goes on.
#[gpui::test]
fn a_closed_pane_ends_neither_the_queue_nor_anothers_sound(cx: &mut TestAppContext) {
    let (view, cx) = window(cx);
    lists(&view, cx, &["w1:p1", "w1:p2"], AgentStatus::Done);
    view.update(cx, |this, _| {
        this.notifications.policy.route = Route::System
    });
    for (pane, kind) in [("w1:p2", Kind::NeedsAttention), ("w1:p1", Kind::Finished)] {
        view.update(cx, |this, _| this.notifications.sending = true);
        let event = Event {
            sound: (pane == "w1:p2").then_some(Sound::Request),
            ..from(pane, kind)
        };
        deliver(&view, cx, event);
    }
    view.update(cx, |this, _| {
        assert_eq!(this.notifications.waiting_posts(), 2);
        let sounds = this.notifications.sounds_for();
        assert_eq!(sounds.and_then(|t| t.pane.as_deref()), Some("w1:p2"));
        this.notifications.sending = true;
    });
    lists(&view, cx, &["w1:p2"], AgentStatus::Blocked);
    view.update(cx, |this, cx| {
        this.notifications.sending = true;
        this.collect_notifications(cx);
        assert_eq!(this.notifications.waiting_posts(), 1);
        assert!(this.notifications.sounds_for().is_some());
        // The host is deleted: what the system shows of it goes too.
        this.notifications.withdrawn.clear();
        let host = this.terminal.reconnect.target.clone();
        this.forget_inbox_host(&host, cx);
        assert!(this.notifications.posted.is_empty());
        assert_eq!(this.notifications.withdrawn.len(), 1);
    });
}
