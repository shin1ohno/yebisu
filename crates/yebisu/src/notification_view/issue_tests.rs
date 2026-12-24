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

fn window(cx: &mut TestAppContext) -> (Entity<Smoke>, &mut VisualTestContext) {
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

fn deliver(view: &Entity<Smoke>, cx: &mut VisualTestContext, event: Event) {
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
        let title = state.toast.as_ref().map(|toast| toast.title);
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
        this.notifications.toast.as_ref().map(|toast| toast.title)
    });
    assert_eq!(title, Some("Agent needs attention"));
    let policy = view.read_with(cx, |this, _| this.notifications.policy.clone());
    assert_eq!(Policy::decode(Some(&policy.encode())).ok(), Some(policy));
}

/// A short toast is a small card; a long one shows all of its text.
#[gpui::test]
fn issue_685_a_toast_is_as_large_as_its_text(cx: &mut TestAppContext) {
    let (view, cx) = window(cx);
    let mut band = |title| {
        view.update(cx, |this, cx| {
            this.notifications.toast = Some(Toast {
                tag: "size".into(),
                title,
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
    let mut shown = 0;
    for turn in 0..20 {
        // Through the window's focused input, as the keyboard does.
        cx.simulate_input("a");
        view.update(cx, |this, cx| {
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
        if let Some(panel) = cx.debug_bounds(PANEL) {
            shown += 1;
            assert!(panel.size.width <= px(340.5), "{panel:?}");
        }
        cx.update(|window, cx| {
            view.read_with(cx, |this, _| {
                assert!(this.key_owner() == KeyOwner::Terminal, "turn {turn}");
                assert!(this.terminal_focus.is_focused(window), "turn {turn}");
                assert!(!this.actions.palette.is_open());
            });
        });
    }
    assert!(shown > 0, "no notification was drawn");
    let typed = peer::sent(&view, &receipts, cx);
    let typed = typed.iter().filter(|e| e.contains(r#"TextCommit("a")"#));
    assert_eq!(typed.count(), 20);
}
