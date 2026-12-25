//! Reports about what a notification draws and when it is silent
//! (docs/parity).
use super::{
    style::{contrast, toast_style},
    tests::{current_target, ready_live, semantic},
    *,
};
use crate::{
    shell::{footer::keys::KeyOwner, search::tests as peer},
    theme::Theme,
};
use gpui::{Entity, TestAppContext, VisualTestContext, size};
use sheprd_client::protocol::SemanticNotificationSound as Sound;

const PANEL: &str = "notification-panel";

pub(super) fn window(cx: &mut TestAppContext) -> (Entity<Smoke>, &mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(900.)));
    view.update(cx, |this, _| {
        current_target(this);
    });
    (view, cx)
}

/// The connected host's first pane says `kind`, two seconds ago.
fn event(kind: Kind) -> Event {
    let live = ready_live();
    let message = sheprd_client::protocol::SemanticNotification {
        kind,
        ..semantic(&live)
    };
    let received = Instant::now() - Duration::from_secs(2);
    Event::capture(&live, message, received).unwrap_or_else(|e| panic!("capture: {e:?}"))
}

pub(super) fn deliver(view: &Entity<Smoke>, cx: &mut VisualTestContext, event: Event) {
    view.update(cx, |this, cx| {
        let pending = &mut this.terminal.live.notifications.pending;
        pending.push_back(event);
        this.collect_notifications(cx);
        cx.notify();
    });
    cx.run_until_parked();
}

/// The edge stands out from every terminal background, the text from the
/// card, and the two kinds of news do not look the same.
#[test]
fn issue_1808_a_toast_stands_out_and_tells_its_kind() {
    let mut themes = crate::theme_picker::SUPPORTED
        .iter()
        .map(|palette| Theme::from_palette(*palette))
        .collect::<Vec<_>>();
    // No light theme yet: the rule holds for one.
    themes.push(Theme {
        background: 0xffffff,
        ..Theme::default()
    });
    for theme in themes {
        let style = |kind| toast_style(kind, &theme);
        let needs = style(Some(Kind::NeedsAttention));
        let done = style(Some(Kind::Finished));
        for style in [needs, done, style(None)] {
            let edge = contrast(style.edge, theme.background);
            assert!(edge >= 3., "{edge} on {:06x}", theme.background);
            let text = contrast(crate::shell::style::color::TEXT, style.fill);
            assert!(text >= 4.5, "{text}");
        }
        assert_ne!(needs.edge, done.edge);
    }
}

pub(super) fn titles(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Option<String> {
    view.read_with(cx, |this, _| {
        let toast = this.notifications.toast.as_ref();
        toast.map(|toast| toast.title.to_string())
    })
}

/// Moves what waits `by` into the past, as if that much time went by.
pub(super) fn pass(view: &Entity<Smoke>, cx: &mut VisualTestContext, by: Duration) {
    view.update(cx, |this, cx| {
        for (event, _) in &mut this.notifications.waiting {
            event.received -= by;
        }
        this.collect_notifications(cx);
        cx.notify();
    });
    cx.run_until_parked();
}

/// The connected host's fixture lists `panes`, all with `status`.
pub(super) fn lists(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    panes: &[&str],
    status: AgentStatus,
) {
    view.update(cx, |this, _| {
        let mut live = ready_live();
        let mut snapshot = live.snapshot.as_deref().cloned();
        let snapshot = snapshot
            .as_mut()
            .unwrap_or_else(|| panic!("fixture snapshot"));
        let (agent, pane) = (snapshot.agents[0].clone(), snapshot.panes[0].clone());
        snapshot.agents.clear();
        snapshot.panes.clear();
        for id in panes {
            let mut agent = agent.clone();
            agent.pane_id = (*id).into();
            agent.agent_status = status;
            snapshot.agents.push(agent);
            let mut pane = pane.clone();
            pane.pane_id = (*id).into();
            snapshot.panes.push(pane);
        }
        live.snapshot = Some(std::sync::Arc::new(snapshot.clone()));
        this.terminal.live = live.clone();
        let inbox = this.terminal.link.inbox.clone();
        *inbox.lock().unwrap_or_else(|e| e.into_inner()) = live;
    });
}

pub(super) fn from(pane: &str, kind: Kind) -> Event {
    Event {
        pane: Some(pane.into()),
        tab: None,
        workspace: None,
        sound: Some(Sound::Request),
        ..event(kind)
    }
}

/// With a delay, an agent that waits for the person is told once it still
/// waits at the end, and not at all when it went on by itself. A finished
/// one is told as before.
#[gpui::test]
fn issue_999_needs_you_can_wait_until_it_lasts(cx: &mut TestAppContext) {
    use AgentStatus::{Blocked, Working};
    for answered in [true, false] {
        let (view, cx) = window(cx);
        lists(&view, cx, &["w1:p1", "w1:p2"], Blocked);
        view.update(cx, |this, _| {
            this.notifications.policy.route = Route::Toast;
            this.notifications.policy.blocked_delay = 30;
        });
        deliver(&view, cx, from("w1:p1", Kind::NeedsAttention));
        assert_eq!(titles(&view, cx), None, "it is held");
        deliver(&view, cx, from("w1:p2", Kind::Finished));
        assert_eq!(titles(&view, cx).as_deref(), Some("Agent finished"));
        // The same agent asks again while it is held.
        deliver(&view, cx, from("w1:p1", Kind::NeedsAttention));
        view.update(cx, |this, _| {
            this.notifications.toast = None;
            this.notifications.sound_context = None;
            // Control Centre is pulled down for a moment.
            this.notifications.pause_foreground();
        });
        if answered {
            lists(&view, cx, &["w1:p1", "w1:p2"], Working);
        }
        pass(&view, cx, Duration::from_secs(27));
        assert_eq!(titles(&view, cx), None, "30 seconds are not over");
        pass(&view, cx, Duration::from_secs(3));
        let wanted = (!answered).then(|| "Agent needs attention".to_owned());
        assert_eq!(titles(&view, cx), wanted);
        view.read_with(cx, |this, _| {
            let sounded = this.notifications.sound_context.is_some();
            assert_eq!(sounded, !answered);
            assert!(this.notifications.waiting.is_empty(), "told once");
            assert!(!this.notifications.status.contains("Stale"));
        });
    }
    // The choice is kept.
    let policy = Policy {
        blocked_delay: 30,
        ..Policy::default()
    };
    assert_eq!(Policy::decode(Some(&policy.encode())).ok(), Some(policy));
}

/// Agents that finish together are one toast that counts them, with one
/// sound; its tap opens the newest.
#[gpui::test]
fn issue_552_agents_that_finish_together_are_one_toast(cx: &mut TestAppContext) {
    use AgentStatus::Done;
    let panes = ["w1:p1", "w1:p2", "w1:p3"];
    let (view, cx) = window(cx);
    lists(&view, cx, &panes, Done);
    view.update(cx, |this, cx| {
        this.notifications.policy.route = Route::Toast;
        for pane in panes {
            let event = from(pane, Kind::Finished);
            this.terminal.live.notifications.pending.push_back(event);
        }
        this.collect_notifications(cx);
    });
    assert_eq!(titles(&view, cx).as_deref(), Some("3 agents finished"));
    view.read_with(cx, |this, _| {
        let tag = this.notifications.toast.as_ref().map(|toast| &toast.tag);
        let posted = this.notifications.posted.iter();
        let opened = posted.filter(|posted| Some(&posted.tag) == tag);
        let opened = opened.filter_map(|posted| posted.target.pane.as_deref());
        assert_eq!(opened.collect::<Vec<_>>(), ["w1:p3"]);
        let first = this.notifications.sound_context.as_ref();
        let first = first.and_then(|target| target.pane.as_deref());
        assert_eq!(first, Some("w1:p1"), "one sound, the first one's");
    });
    deliver(&view, cx, from("w1:p2", Kind::NeedsAttention));
    assert_eq!(
        titles(&view, cx).as_deref(),
        Some("Agent needs attention"),
        "other news is not counted"
    );
}

/// The system takes one request at a time: a burst is one notification that
/// counts, and one that waits for its turn is not lost.
#[gpui::test]
fn issue_552_a_burst_is_one_system_notification(cx: &mut TestAppContext) {
    use AgentStatus::Done;
    let panes = ["w1:p1", "w1:p2", "w1:p3"];
    let (view, cx) = window(cx);
    lists(&view, cx, &panes, Done);
    view.update(cx, |this, cx| {
        this.notifications.policy.route = Route::System;
        for (pane, kind) in [
            (panes[0], Kind::NeedsAttention),
            (panes[1], Kind::Finished),
            (panes[2], Kind::Finished),
        ] {
            let pending = &mut this.terminal.live.notifications.pending;
            pending.push_back(from(pane, kind));
        }
        for _ in 0..4 {
            this.collect_notifications(cx);
        }
        let sent = this.notifications.sent.iter();
        let sent = sent.map(|(_, title)| title.as_str()).collect::<Vec<_>>();
        assert_eq!(sent, ["Agent needs attention", "2 agents finished"]);
    });
    // A later one within three seconds stands in for the one before.
    deliver(&view, cx, from(panes[0], Kind::Finished));
    view.read_with(cx, |this, _| {
        let last = this.notifications.sent.last();
        assert_eq!(
            last.map(|(_, title)| title.as_str()),
            Some("3 agents finished")
        );
    });
}

/// The toast sits in the chosen corner, clear of the tab row and of the
/// status bar.
#[gpui::test]
fn issue_419_the_toast_sits_in_the_chosen_corner(cx: &mut TestAppContext) {
    use crate::notifications::Corner;
    let (view, cx) = window(cx);
    for corner in [
        Corner::TopLeft,
        Corner::TopRight,
        Corner::BottomLeft,
        Corner::BottomRight,
    ] {
        let policy = Policy {
            route: Route::Toast,
            corner,
            ..Policy::default()
        };
        assert_eq!(
            Policy::decode(Some(&policy.encode())).ok(),
            Some(policy.clone())
        );
        view.update(cx, |this, cx| {
            this.terminal.open = true;
            this.notifications.policy = policy;
            this.notifications.toast = Some(Toast {
                tag: "corner".into(),
                title: "Saved".into(),
                kind: Kind::Custom,
                expires: Instant::now() + Duration::from_secs(60),
            });
            cx.notify();
        });
        cx.run_until_parked();
        let panel = cx.debug_bounds(PANEL);
        let panel = panel.unwrap_or_else(|| panic!("{corner:?}: no toast"));
        let (row, bar) = cx.update(|window, cx| {
            let layout = view.read(cx).frame_layout(window);
            (layout.tab_row, layout.status_bar)
        });
        if corner.left() {
            assert!(panel.left() <= px(16.), "{corner:?} {panel:?}");
        } else {
            assert!(panel.right() >= px(1200. - 16.), "{corner:?} {panel:?}");
        }
        if corner.top() {
            let below = px(row.y + row.height);
            assert!(row.height > 0. && panel.top() >= below, "{corner:?}");
            assert!(panel.top() <= below + px(16.), "{corner:?} {panel:?}");
        } else {
            assert!(panel.bottom() <= px(bar.y), "{corner:?} {panel:?}");
            assert!(panel.bottom() >= px(bar.y - 32.), "{corner:?} {panel:?}");
        }
    }
}

/// A script's own notification on Herdr 1 arrives; its text stays out.
#[gpui::test]
fn issue_312_a_custom_notification_of_herdr1_is_shown(cx: &mut TestAppContext) {
    let (view, cx) = window(cx);
    view.update(cx, |this, _| this.notifications.policy.route = Route::Toast);
    deliver(&view, cx, event(Kind::Custom));
    assert_eq!(titles(&view, cx).as_deref(), Some("New notification"));
}

/// Sound off: the toast comes without a sound.
#[test]
fn issue_1565_sound_off_plays_nothing() {
    for sound in [false, true] {
        let live = ready_live();
        let event = Event {
            sound: Some(Sound::Done),
            ..event(Kind::Finished)
        };
        let target = event.context("host".into(), crate::shell::HerdrKind::Herdr1, 1);
        let mut state = State::default();
        state.policy.route = Route::Toast;
        state.policy.sound = sound;
        let active = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let inbox = std::sync::Arc::new(std::sync::Mutex::new(live));
        state.submit(event, target, active, inbox, false);
        assert_eq!(state.sound.is_some(), sound);
        assert_eq!(state.sound_context.is_some(), sound);
        let title = state.toast.as_ref().map(|toast| toast.title.as_ref());
        assert_eq!(title, Some("Agent finished"));
    }
}

/// Delivery Off, Mute and Quiet hours: an event draws nothing at all, also
/// one that is stale or names no pane. Settings still tells why.
#[gpui::test]
fn issue_430_turned_off_notifications_draw_nothing(cx: &mut TestAppContext) {
    let toast = Policy {
        route: Route::Toast,
        ..Policy::default()
    };
    let quiet = Some((0, 1440));
    let policies = [
        (Policy::default(), "Disabled"),
        (
            Policy {
                muted: true,
                ..toast.clone()
            },
            "Muted",
        ),
        (
            Policy {
                quiet,
                ..toast.clone()
            },
            "QuietHours",
        ),
    ];
    for (policy, why) in policies {
        let (view, cx) = window(cx);
        view.update(cx, |this, _| this.notifications.policy = policy);
        let quiet = |cx: &mut VisualTestContext, wanted: &str| {
            view.read_with(cx, |this, _| {
                assert!(this.notifications.toast.is_none());
                assert_eq!(this.notifications.visible_status(), "", "{why}");
                assert!(this.notifications.status.contains(wanted), "{why}");
            });
            assert_eq!(cx.debug_bounds(PANEL), None, "{why}");
        };
        deliver(&view, cx, event(Kind::NeedsAttention));
        quiet(cx, why);
        let mut late = event(Kind::Finished);
        late.received -= Duration::from_secs(60);
        deliver(&view, cx, late);
        view.update(cx, |this, cx| {
            this.terminal.live.notifications.failure = Some(Failure::InvalidTarget);
            this.collect_notifications(cx);
            cx.notify();
        });
        cx.run_until_parked();
        quiet(cx, "");
    }
    // The same event with nothing turned off is drawn.
    let (view, cx) = window(cx);
    view.update(cx, |this, _| this.notifications.policy = toast);
    deliver(&view, cx, event(Kind::NeedsAttention));
    assert!(cx.debug_bounds(PANEL).is_some());
}

/// "Needs you only" turns the finished toast off alone.
#[gpui::test]
fn issue_74_finished_toasts_can_be_off_alone(cx: &mut TestAppContext) {
    let (view, cx) = window(cx);
    view.update(cx, |this, _| {
        this.notifications.policy = Policy {
            route: Route::Toast,
            finished: false,
            ..Policy::default()
        }
    });
    deliver(
        &view,
        cx,
        Event {
            sound: Some(Sound::Done),
            ..event(Kind::Finished)
        },
    );
    assert_eq!(cx.debug_bounds(PANEL), None);
    view.read_with(cx, |this, _| {
        assert!(this.notifications.toast.is_none());
        assert!(this.notifications.sound_context.is_none());
    });
    deliver(&view, cx, event(Kind::NeedsAttention));
    let title = view.read_with(cx, |this, _| {
        this.notifications
            .toast
            .as_ref()
            .map(|toast| toast.title.to_string())
    });
    assert_eq!(title.as_deref(), Some("Agent needs attention"));
    let policy = view.read_with(cx, |this, _| this.notifications.policy.clone());
    assert_eq!(Policy::decode(Some(&policy.encode())).ok(), Some(policy));
}

/// A short toast is a small card; a long one shows all of its text.
#[gpui::test]
fn issue_685_a_toast_is_as_large_as_its_text(cx: &mut TestAppContext) {
    let (view, cx) = window(cx);
    let mut band = |title: &'static str| {
        view.update(cx, |this, cx| {
            this.notifications.toast = Some(Toast {
                tag: "size".into(),
                title: SharedString::new_static(title),
                kind: Kind::Custom,
                expires: Instant::now() + Duration::from_secs(60),
            });
            cx.notify();
        });
        cx.run_until_parked();
        let bounds = cx.debug_bounds(PANEL);
        bounds
            .unwrap_or_else(|| panic!("{title} is not painted"))
            .size
    };
    let short = band("Saved");
    let long = band(
        "The folder of this tab was deleted on the computer, so the new tab opened in your home \
         folder and not where you were working",
    );
    let line = px(crate::shell::style::text::BASE);
    assert!(
        short.width < px(200.) && short.height < px(72.),
        "{short:?}"
    );
    assert!(long.width <= px(340.5), "{long:?}");
    assert!(
        long.height >= short.height + line * 2.,
        "{short:?} {long:?}"
    );
}

/// A notification while the person types takes no key and opens nothing.
#[gpui::test]
fn review_14849838548_a_toast_never_takes_the_keys(cx: &mut TestAppContext) {
    let (view, receipts, cx) = peer::terminal(cx);
    view.update(cx, |this, _| {
        this.notifications.policy.route = Route::Toast;
        this.notifications.policy.sound = false;
    });
    cx.update(|window, cx| {
        window.activate_window();
        view.update(cx, |this, cx| this.terminal_focus.focus(window, cx));
    });
    peer::sent(&view, &receipts, cx);
    for turn in 0..20 {
        // Through the window's focused input, as the keyboard does.
        cx.simulate_input("a");
        view.update(cx, |this, cx| {
            // The agent asks anew at each turn, away from the person's eyes:
            // each turn has a banner of its own.
            this.shell.inbox.note_window(false);
            for (step, status) in [AgentStatus::Working, AgentStatus::Blocked]
                .into_iter()
                .enumerate()
            {
                let live = &mut this.terminal.live;
                let snapshot = live.snapshot.as_deref().cloned();
                let mut snapshot = snapshot.unwrap_or_else(|| panic!("fixture snapshot"));
                snapshot.agents[0].agent_status = status;
                snapshot.agents[0].state_change_seq = 100 + turn * 2 + step as u64;
                live.snapshot = Some(std::sync::Arc::new(snapshot));
                this.note_inbox_update();
                this.poll_inbox(cx);
                assert_eq!(this.has_banners(), status == AgentStatus::Blocked);
            }
            let live = &this.terminal.live;
            let message = sheprd_client::protocol::SemanticNotification {
                kind: Kind::NeedsAttention,
                ..semantic(live)
            };
            let received = Instant::now() - Duration::from_secs(2);
            let event = Event::capture(live, message, received)
                .unwrap_or_else(|error| panic!("capture: {error:?}"));
            this.terminal.live.notifications.pending.push_back(event);
            this.collect_notifications(cx);
            this.poll_inbox(cx);
            cx.notify();
        });
        cx.run_until_parked();
        let panel = cx.debug_bounds(PANEL);
        let panel = panel.unwrap_or_else(|| panic!("turn {turn}: nothing is drawn"));
        assert!(panel.size.width <= px(340.5), "{panel:?}");
        cx.update(|window, cx| {
            view.read_with(cx, |this, _| {
                assert!(this.key_owner() == KeyOwner::Terminal, "turn {turn}");
                assert!(this.terminal_focus.is_focused(window), "turn {turn}");
                assert!(!this.actions.palette.is_open());
            });
        });
    }
    let typed = peer::sent(&view, &receipts, cx);
    let typed = typed.iter().filter(|e| e.contains(r#"TextCommit("a")"#));
    assert_eq!(typed.count(), 20);
}
