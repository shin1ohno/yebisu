//! Actual Smoke/Link adapters, never fake OS delivery receipts.
use super::*;
use gpui::{AppContext, TestAppContext};
fn target() -> TargetContext {
    TargetContext {
        host: "fixture@private-peer".into(),
        herdr: crate::shell::HerdrKind::Herdr1,
        generation: 1,
        boot: "fixture-boot".into(),
        pane: Some("fixture-pane".into()),
        tab: None,
        workspace: None,
    }
}
#[gpui::test]
fn stale_response_and_actions_cannot_reconnect_or_replay(cx: &mut TestAppContext) {
    let view = cx.new(Smoke::new);
    view.update(cx, |this, cx| {
        this.terminal.reconnect.target = "fixture@private-peer".into();
        let generation = this.terminal.link.generation;
        this.notifications.posted.push_back(Posted {
            tag: "old".into(),
            target: target(),
            received: Instant::now(),
            with: Vec::new(),
        });
        this.open_notification("old", false, cx);
        assert!(this.notifications.posted.is_empty());
        assert!(this.notifications.status.contains("Disconnected"));
        assert!(!this.terminal.open);
        assert!(!this.setup.busy);
        assert!(this.terminal.link.handle.is_none());
        assert_eq!(this.terminal.link.generation, generation);
        this.open_notification("old", false, cx);
        assert!(this.notifications.status.contains("Stale"));
        this.notifications.posted.push_back(Posted {
            tag: "action".into(),
            target: target(),
            received: Instant::now(),
            with: Vec::new(),
        });
        this.open_notification("action", true, cx);
        assert!(this.notifications.status.contains("InvalidTarget"));
        assert!(this.terminal.link.handle.is_none());
        assert_eq!(this.terminal.link.generation, generation);
    });
}
#[test]
fn pause_invalidates_proof_before_reader_shutdown() {
    let mut link = crate::link::Link::default();
    let old = link.notification_active.clone();
    assert!(old.load(std::sync::atomic::Ordering::Acquire));
    link.pause();
    assert!(!old.load(std::sync::atomic::Ordering::Acquire));
    assert!(
        link.notification_active
            .load(std::sync::atomic::Ordering::Acquire)
    );
    let latest = link.notification_active.clone();
    drop(link);
    assert!(!latest.load(std::sync::atomic::Ordering::Acquire));
}
#[test]
fn inactive_removes_foreground_effects_but_background_invalidates_taps() {
    let mut state = State::default();
    state.posted.push_back(Posted {
        tag: "current".into(),
        target: target(),
        received: Instant::now(),
        with: Vec::new(),
    });
    state.toast = Some(Toast {
        tag: "current".into(),
        title: "Agent finished".into(),
        kind: Kind::Finished,
        expires: Instant::now() + Duration::from_secs(5),
    });
    state.pause_foreground();
    assert!(state.toast.is_none());
    assert_eq!(state.posted.len(), 1);
    state.invalidate();
    assert!(state.posted.is_empty());
    assert!(state.waiting.is_empty());
}
#[test]
fn old_submission_completion_cannot_claim_success_after_invalidation() {
    let mut state = State::default();
    let old = state.epoch;
    state.invalidate();
    state
        .sender
        .try_send((old, Ok(())))
        .unwrap_or_else(|e| panic!("fixture: {e}"));
    assert!(!state.poll());
    assert!(state.status.is_empty());
}

#[gpui::test]
fn modal_response_is_consumed_without_focus_command_or_key_owner_change(cx: &mut TestAppContext) {
    let view = cx.new(Smoke::new);
    view.update(cx, |this, cx| {
        this.settings_modal = true;
        this.terminal.open = true;
        let generation = this.terminal.link.generation;
        this.notifications.posted.push_back(Posted {
            tag: "modal".into(),
            target: target(),
            received: Instant::now(),
            with: Vec::new(),
        });
        this.open_notification("modal", false, cx);
        assert!(this.settings_modal);
        assert!(this.terminal.open);
        assert!(this.notifications.posted.is_empty());
        assert!(this.notifications.status.contains("Busy"));
        assert_eq!(this.terminal.link.generation, generation);
        assert!(this.terminal.link.handle.is_none());
    });
}

pub(super) const HOST: &str = "fixture@private-peer";

pub(super) fn ready_live() -> crate::live::Live {
    let snapshot: sheprd_client::protocol::ClientShellSnapshot =
        serde_json::from_str(crate::mock_peer::SNAPSHOT).unwrap_or_else(|e| panic!("fixture: {e}"));
    let mut live = crate::live::Live::default();
    live.connected = true;
    live.apply(sheprd_client::ClientEvent::Snapshot(std::sync::Arc::new(
        snapshot,
    )));
    live.apply(sheprd_client::ClientEvent::Surface(std::sync::Arc::new(
        crate::mock_peer::surface(7),
    )));
    live
}

pub(super) fn semantic(live: &crate::live::Live) -> sheprd_client::protocol::SemanticNotification {
    use sheprd_client::protocol::{SemanticNotification, SemanticNotificationKind as Kind};
    SemanticNotification {
        kind: Kind::Finished,
        title: "redacted".into(),
        body: None,
        sound: None,
        agent: None,
        workspace_id: None,
        tab_id: None,
        pane_id: live
            .snapshot
            .as_ref()
            .and_then(|s| s.panes.first().map(|p| p.pane_id.clone())),
        position: None,
    }
}

/// Installs a coherent reader state for HOST and returns a target bound to it.
pub(super) fn current_target(this: &mut Smoke) -> TargetContext {
    this.terminal.reconnect.target = HOST.into();
    let live = ready_live();
    let target = Event::capture(&live, semantic(&live), Instant::now())
        .unwrap_or_else(|e| panic!("capture: {e:?}"))
        .context(
            HOST.into(),
            crate::shell::HerdrKind::Herdr1,
            this.terminal.link.generation,
        );
    *this
        .terminal
        .link
        .inbox
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = live;
    target
}

/// Holds the reader's inbox lock on another thread while `during` runs.
fn with_reader_lock<T>(
    inbox: &std::sync::Arc<std::sync::Mutex<crate::live::Live>>,
    during: impl FnOnce() -> T,
) -> T {
    let (locked, wait_locked) = mpsc::channel();
    let (release, wait_release) = mpsc::channel::<()>();
    std::thread::scope(|scope| {
        scope.spawn(move || {
            let _guard = inbox.lock().unwrap_or_else(|e| e.into_inner());
            let _ = locked.send(());
            let _ = wait_release.recv();
        });
        wait_locked
            .recv()
            .unwrap_or_else(|e| panic!("reader thread did not take the lock: {e}"));
        let result = during();
        let _ = release.send(());
        result
    })
}

#[gpui::test]
fn reader_lock_contention_never_cancels_a_valid_posted_notification(cx: &mut TestAppContext) {
    let view = cx.new(Smoke::new);
    view.update(cx, |this, cx| {
        let target = current_target(this);
        this.notifications.posted.push_back(Posted {
            tag: "current".into(),
            target,
            received: Instant::now(),
            with: Vec::new(),
        });
        let inbox = this.terminal.link.inbox.clone();
        with_reader_lock(&inbox, || {
            for _ in 0..50 {
                this.collect_notifications(cx);
            }
        });
        assert_eq!(this.notifications.posted.len(), 1);
        assert!(!this.notifications.status.contains("Stale"));
        this.collect_notifications(cx);
        assert_eq!(this.notifications.posted.len(), 1);
        // A decided mismatch is still cancelled, so the fix is not a blanket skip.
        this.notifications.posted[0].target.boot = "other-boot".into();
        this.collect_notifications(cx);
        assert!(this.notifications.posted.is_empty());
        assert!(this.notifications.status.contains("Stale"));
    });
}

#[gpui::test]
fn reader_lock_contention_defers_a_waiting_event_instead_of_dropping_it(cx: &mut TestAppContext) {
    let view = cx.new(Smoke::new);
    view.update(cx, |this, cx| {
        let target = current_target(this);
        let live = ready_live();
        let aged = Instant::now()
            .checked_sub(Duration::from_secs(2))
            .unwrap_or_else(|| panic!("clock too young for the fixture"));
        let event = Event::capture(&live, semantic(&live), aged)
            .unwrap_or_else(|e| panic!("capture: {e:?}"));
        this.notifications.waiting.push_back((event, target));
        let inbox = this.terminal.link.inbox.clone();
        with_reader_lock(&inbox, || this.collect_notifications(cx));
        assert_eq!(this.notifications.waiting.len(), 1);
        assert!(!this.notifications.status.contains("Busy"));
        // Once the reader is free the event is decided; the default route is Off.
        this.collect_notifications(cx);
        assert!(this.notifications.waiting.is_empty());
        assert!(this.notifications.status.contains("Disabled"));
    });
}

#[gpui::test]
fn terminal_closed_to_the_hosts_list_still_receives_current_host_notifications(
    cx: &mut TestAppContext,
) {
    let view = cx.new(Smoke::new);
    view.update(cx, |this, cx| {
        current_target(this);
        this.terminal.open = false;
        {
            let mut inbox = this
                .terminal
                .link
                .inbox
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let event = semantic(&inbox);
            inbox.apply(sheprd_client::ClientEvent::Message(
                sheprd_client::protocol::ServerMessage::SemanticNotification(event),
            ));
            inbox.clipboard.push_back("osc52 while closed".into());
        }
        this.poll_terminal(cx);
        assert_eq!(this.terminal.live.notifications.pending.len(), 1);
        assert!(
            this.terminal.live.clipboard.is_empty(),
            "a closed terminal drops clipboard effects, as a hidden host does"
        );
        this.collect_notifications(cx);
        assert_eq!(this.notifications.waiting.len(), 1);
        assert!(this.terminal.live.notifications.pending.is_empty());
    });
}

#[gpui::test]
fn refused_tap_keeps_the_open_terminal_and_busy_keeps_the_single_use_tag(cx: &mut TestAppContext) {
    let view = cx.new(Smoke::new);
    view.update(cx, |this, cx| {
        let target = current_target(this);
        this.terminal.open = true;
        let mut elsewhere = target.clone();
        elsewhere.host = "other@private-peer".into();
        for (tag, target) in [("gone", elsewhere), ("busy", target)] {
            this.notifications.posted.push_back(Posted {
                tag: tag.into(),
                target,
                received: Instant::now(),
                with: Vec::new(),
            });
        }
        this.open_notification("gone", false, cx);
        assert!(
            this.terminal.open,
            "a refused tap must not close the terminal"
        );
        assert!(this.notifications.status.contains("Disconnected"));
        assert!(this.notifications.posted.iter().all(|p| p.tag != "gone"));
        let inbox = this.terminal.link.inbox.clone();
        with_reader_lock(&inbox, || this.open_notification("busy", false, cx));
        assert!(this.terminal.open);
        assert!(this.notifications.status.contains("Busy"));
        assert!(
            this.notifications.posted.iter().any(|p| p.tag == "busy"),
            "a transient Busy must not spend the tag"
        );
        this.open_notification("busy", false, cx);
        assert!(this.notifications.posted.iter().all(|p| p.tag != "busy"));
    });
}

#[gpui::test]
fn lifecycle_phases_gate_foreground_effects_and_background_clears_pending(cx: &mut TestAppContext) {
    use gpui::AppLifecyclePhase as Phase;
    let view = cx.new(Smoke::new);
    view.update(cx, |this, _| {
        let target = current_target(this);
        let live = ready_live();
        let event = Event::capture(&live, semantic(&live), Instant::now())
            .unwrap_or_else(|e| panic!("capture: {e:?}"));
        this.terminal
            .live
            .notifications
            .push(Ok(event), Instant::now());
        this.notifications.posted.push_back(Posted {
            tag: "current".into(),
            target,
            received: Instant::now(),
            with: Vec::new(),
        });
        this.notifications.toast = Some(Toast {
            tag: "current".into(),
            title: "Agent finished".into(),
            kind: Kind::Finished,
            expires: Instant::now() + Duration::from_secs(5),
        });
        this.notification_lifecycle(Phase::Inactive);
        assert!(!this.notifications.active);
        assert!(this.notifications.toast.is_none());
        assert_eq!(this.notifications.posted.len(), 1);
        assert_eq!(this.terminal.live.notifications.pending.len(), 1);
        this.notification_lifecycle(Phase::Active);
        assert!(this.notifications.active);
        this.notification_lifecycle(Phase::Foreground);
        assert!(!this.notifications.active);
        this.notification_lifecycle(Phase::Background);
        assert!(!this.notifications.active);
        assert!(this.notifications.posted.is_empty());
        assert!(this.terminal.live.notifications.pending.is_empty());
        this.notifications.active = true;
        this.notification_lifecycle(Phase::Disconnected);
        assert!(!this.notifications.active);
    });
}

#[gpui::test]
fn an_undecided_event_does_not_hold_back_another_hosts_event(cx: &mut TestAppContext) {
    let view = cx.new(Smoke::new);
    view.update(cx, |this, cx| {
        let first = current_target(this);
        // Host A's projection is waiting for its surface but still holds the target:
        // undecided. Host B is hidden and fully current.
        {
            let mut live = this
                .terminal
                .link
                .inbox
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            live.pending_snapshot = live.snapshot.clone();
        }
        let hidden_host = "hidden@private-peer";
        let mut hidden = TerminalView::default();
        hidden.reconnect.target = hidden_host.into();
        let live = ready_live();
        let second = Event::capture(&live, semantic(&live), Instant::now())
            .unwrap_or_else(|e| panic!("capture: {e:?}"))
            .context(
                hidden_host.into(),
                crate::shell::HerdrKind::Herdr1,
                hidden.link.generation,
            );
        *hidden.link.inbox.lock().unwrap_or_else(|e| e.into_inner()) = live;
        this.board.hidden.insert(hidden_host.into(), hidden);
        let aged = Instant::now()
            .checked_sub(Duration::from_secs(2))
            .unwrap_or_else(|| panic!("clock too young for the fixture"));
        for target in [first, second] {
            let live = ready_live();
            let event = Event::capture(&live, semantic(&live), aged)
                .unwrap_or_else(|e| panic!("capture: {e:?}"));
            this.notifications.waiting.push_back((event, target));
        }
        this.collect_notifications(cx);
        // B was decided and submitted (route Off reports Disabled); A is still queued.
        assert!(this.notifications.status.contains("Disabled"));
        assert_eq!(this.notifications.waiting.len(), 1);
        assert_eq!(this.notifications.waiting[0].1.host, HOST);
    });
}

#[gpui::test]
fn pending_notification_uses_the_hidden_core_link_on_a_mixed_host(cx: &mut TestAppContext) {
    use crate::shell::HerdrKind;

    let view = cx.new(Smoke::new);
    view.update(cx, |this, cx| {
        this.select_host_kind(HOST, HerdrKind::Herdr2);
        this.select_host_kind(HOST, HerdrKind::Herdr1);
        assert!(!this.terminal.live.connected);
        let hidden = this
            .board
            .hidden_core
            .get_mut(HOST)
            .unwrap_or_else(|| panic!("paired core"));
        let live = ready_live();
        let event = Event::capture(&live, semantic(&live), Instant::now())
            .unwrap_or_else(|error| panic!("capture: {error:?}"));
        *hidden
            .link
            .inbox
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = live;
        hidden.live.notifications.pending.push_back(event.clone());

        this.collect_notifications(cx);
        let (waiting, target) = this
            .notifications
            .waiting
            .front_mut()
            .unwrap_or_else(|| panic!("notification from the hidden core"));
        assert_eq!(target.herdr, HerdrKind::Herdr2);
        waiting.received -= Duration::from_secs(2);
        this.collect_notifications(cx);
        assert!(this.notifications.waiting.is_empty());
        assert_eq!(this.notifications.status, "Notifications: Disabled");

        this.board
            .hidden_core
            .get_mut(HOST)
            .unwrap_or_else(|| panic!("paired core"))
            .live
            .notifications
            .pending
            .push_back(event);
        this.notification_lifecycle(gpui::AppLifecyclePhase::Background);
        assert!(
            this.board.hidden_core[HOST]
                .live
                .notifications
                .pending
                .is_empty()
        );
    });
}

#[test]
fn shared_display_predicate_survives_contention_and_stays_revoked_after_a_mismatch() {
    let live = ready_live();
    let target = Event::capture(&live, semantic(&live), Instant::now())
        .unwrap_or_else(|e| panic!("capture: {e:?}"))
        .context(HOST.into(), crate::shell::HerdrKind::Herdr1, 1);
    let inbox = std::sync::Arc::new(std::sync::Mutex::new(live));
    let active = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let current = display_predicate(
        active.clone(),
        Policy::default(),
        Instant::now(),
        target,
        inbox.clone(),
    );
    assert!(current());
    with_reader_lock(&inbox, || {
        for _ in 0..1000 {
            assert!(current(), "contention must not cancel sound or display");
        }
    });
    assert!(current());
    // A decided mismatch (the reader moved to another boot) revokes it for good.
    let mut other: sheprd_client::protocol::ClientShellSnapshot =
        serde_json::from_str(crate::mock_peer::SNAPSHOT).unwrap_or_else(|e| panic!("fixture: {e}"));
    other.boot_id = "another-boot".into();
    let valid = {
        let mut live = inbox.lock().unwrap_or_else(|e| e.into_inner());
        let valid = live.snapshot.clone();
        live.snapshot = Some(std::sync::Arc::new(other));
        valid
    };
    assert!(!current());
    inbox.lock().unwrap_or_else(|e| e.into_inner()).snapshot = valid;
    assert!(!current(), "revocation is sticky");
    with_reader_lock(&inbox, || assert!(!current()));
    // An inactive app is never current, whatever the reader says.
    let inactive = display_predicate(
        std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        Policy::default(),
        Instant::now(),
        TargetContext {
            host: HOST.into(),
            herdr: crate::shell::HerdrKind::Herdr1,
            generation: 1,
            boot: "x".into(),
            pane: None,
            tab: None,
            workspace: None,
        },
        inbox,
    );
    assert!(!inactive());
}

#[test]
fn toast_clears_the_software_keyboard() {
    use gpui::{Edges, WindowInsets};
    assert_eq!(overlay_bottom(&WindowInsets::default()), px(0.));
    let keyboard = WindowInsets {
        ime: Edges {
            bottom: px(318.),
            ..Default::default()
        },
        ..Default::default()
    };
    assert_eq!(overlay_bottom(&keyboard), px(318.));
    let negative = WindowInsets {
        ime: Edges {
            bottom: px(-4.),
            ..Default::default()
        },
        ..Default::default()
    };
    assert_eq!(overlay_bottom(&negative), px(0.));
}

#[test]
fn status_line_expires_like_the_toast_but_the_settings_text_stays() {
    let mut state = State::default();
    state.fail(Failure::Overflow);
    let now = Instant::now();
    assert_eq!(state.visible_status_at(now), "Notifications: Overflow");
    let later = now + STATUS_TTL + Duration::from_millis(1);
    assert_eq!(state.visible_status_at(later), "");
    assert_eq!(
        state.status, "Notifications: Overflow",
        "the notification settings page keeps showing the same text"
    );
    state.status_until = Instant::now().checked_sub(Duration::from_secs(1));
    assert!(state.poll(), "expiry must request a redraw");
    assert_eq!(state.visible_status(), "");
    assert!(!state.poll(), "and only once");
    state.fail(Failure::Busy);
    assert_eq!(state.visible_status(), "Notifications: Busy");
}

#[test]
fn nothing_is_drawn_over_the_terminal_without_a_toast_status_or_control() {
    assert!(!overlay_needed(false, "", false));
    assert!(overlay_needed(true, "", false));
    assert!(overlay_needed(false, "Notifications: Busy", false));
    assert!(overlay_needed(false, "", true));
}

#[gpui::test]
fn expired_status_is_redrawn_away_by_the_notification_tick(cx: &mut TestAppContext) {
    let view = cx.new(Smoke::new);
    view.update(cx, |this, cx| {
        this.notifications.fail(Failure::Busy);
        assert!(this.notifications.visible_status().contains("Busy"));
        this.notifications.status_until = Instant::now().checked_sub(Duration::from_secs(1));
        this.collect_notifications(cx);
        assert_eq!(this.notifications.visible_status(), "");
        assert!(this.notifications.status.contains("Busy"));
    });
}

/// Minimised on a Mac is like another app in front: earlier notifications
/// stay, and an event goes to the system.
#[gpui::test]
fn a_minimised_mac_window_still_posts_to_the_system(cx: &mut TestAppContext) {
    use gpui::AppLifecyclePhase as Phase;
    for on_mac in [true, false] {
        let view = cx.new(Smoke::new);
        view.update(cx, |this, cx| {
            this.on_mac = on_mac;
            this.notifications.policy.route = Route::System;
            let target = current_target(this);
            this.notifications.posted.push_back(Posted {
                tag: "before".into(),
                target,
                received: Instant::now(),
                with: Vec::new(),
            });
            this.lifecycle(Phase::Inactive, cx);
            this.lifecycle(Phase::Background, cx);
            assert!(!this.notifications.active);

            let live = ready_live();
            let received = Instant::now() - Duration::from_secs(2);
            let event = Event::capture(&live, semantic(&live), received)
                .unwrap_or_else(|e| panic!("capture: {e:?}"));
            let pending = &mut this.terminal.live.notifications.pending;
            pending.push_back(event);
            this.collect_notifications(cx);
            let posted = this.notifications.posted.len();
            if on_mac {
                assert_eq!(posted, 2, "{}", this.notifications.status);
            } else {
                assert_eq!(posted, 0);
                assert_eq!(this.notifications.status, "Notifications: Disconnected");
            }
        });
    }
}

/// Taps a system notification for the agent in `w2:p2` of host A, and gives
/// what was asked of the host. A move under way or the reader may hold the
/// connection for a moment; the tap is kept then.
fn tap_agents_notification(
    view: &gpui::Entity<Smoke>,
    receipts: &crate::shell::search::tests::Receipts,
    cx: &mut gpui::VisualTestContext,
) -> Vec<String> {
    view.update(cx, |this, _| {
        let boot = crate::board::snapshot(&this.terminal.live).map(|s| s.boot_id.clone());
        this.notifications.policy.route = Route::System;
        this.notifications.posted.push_back(Posted {
            tag: "agent".into(),
            target: TargetContext {
                host: "A".into(),
                generation: this.terminal.link.generation,
                boot: boot.unwrap_or_default(),
                pane: Some("w2:p2".into()),
                ..target()
            },
            received: Instant::now(),
            with: Vec::new(),
        });
    });
    for _ in 0..50 {
        view.update(cx, |this, cx| {
            // As the app does each frame: a move under way may end.
            this.poll_terminal(cx);
            this.open_notification("agent", false, cx);
        });
        cx.run_until_parked();
        let asked = crate::shell::search::tests::requests(receipts);
        if !asked.is_empty() {
            return asked;
        }
    }
    let status = view.read_with(cx, |this, _| this.notifications.status.clone());
    panic!("the tap was not taken: {status}");
}

fn click(cx: &mut gpui::VisualTestContext, button: &'static str) {
    let at = cx.debug_bounds(button).map(|bounds| bounds.center());
    let at = at.unwrap_or_else(|| panic!("{button} is not painted"));
    cx.simulate_click(at, gpui::Modifiers::none());
    cx.run_until_parked();
}

/// #1137: a tapped notification selects its agent, and in a narrow window
/// nothing stays drawn over that agent's terminal.
#[gpui::test]
fn issue_1137_a_tapped_notification_shows_the_agent_not_the_drawer(cx: &mut TestAppContext) {
    use crate::shell::search::tests as peer;
    for (button, panel) in [
        ("shell-compact-menu", "shell-compact-sidebar"),
        ("shell-compact-tab-switcher", "shell-compact-tabs"),
    ] {
        let (view, receipts, cx) = peer::terminal_at(cx, "A", 320.);
        peer::requests(&receipts);
        click(cx, button);
        assert!(cx.debug_bounds(panel).is_some());
        view.update(cx, |this, _| this.shell.frame.overflow_open = true);
        let asked = tap_agents_notification(&view, &receipts, cx);
        assert_eq!(asked.len(), 1, "{asked:?}");
        assert!(asked[0].contains("w2:p2"), "{asked:?}");
        assert!(cx.debug_bounds(panel).is_none(), "{panel} lies over it");
        view.read_with(cx, |this, _| {
            assert!(this.terminal.open && !this.shell.frame.overflow_open);
        });
    }
}

/// #1137: the drawer stays while a name is typed in it; the name is kept.
#[gpui::test]
fn issue_1137_a_tapped_notification_keeps_a_name_being_typed(cx: &mut TestAppContext) {
    use crate::shell::{
        rename::{RenameAnchor, tests as rename},
        search::tests as peer,
    };
    let (view, receipts, cx) = peer::terminal_at(cx, "A", 320.);
    peer::requests(&receipts);
    let field = rename::install_fake(&view, cx);
    click(cx, "shell-compact-menu");
    let space = rename::space("w1");
    rename::opened(&view, &field, cx, space, RenameAnchor::SpaceRow);
    rename::draw(&view, cx);
    tap_agents_notification(&view, &receipts, cx);
    rename::draw(&view, cx);
    let status = rename::status(&view, cx);
    assert_eq!(field.dismissed(), 0, "the typed name is gone: {status}");
}

/// #1137: a row's menu that was open in the drawer is closed, not hidden.
#[gpui::test]
fn issue_1137_a_row_menu_does_not_come_back_with_the_drawer(cx: &mut TestAppContext) {
    use crate::shell::{search::tests as peer, sidebar::long_press::PressedRow};
    const EDIT: &str = "sidebar-long-press-host.edit";
    let (view, receipts, cx) = peer::terminal_at(cx, "A", 320.);
    peer::requests(&receipts);
    click(cx, "shell-compact-menu");
    view.update(cx, |this, cx| {
        let at = gpui::point(px(60.), px(300.));
        this.sidebar_long_press(PressedRow::Host("A".into()), at);
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds(EDIT).is_some());
    tap_agents_notification(&view, &receipts, cx);
    click(cx, "shell-compact-menu");
    assert!(cx.debug_bounds("shell-compact-sidebar").is_some());
    assert!(cx.debug_bounds(EDIT).is_none(), "the old menu is back");
}

/// A compaction in the middle of a task says "finished"; the agent goes on.
#[gpui::test]
fn issue_1021_a_finish_that_was_none_is_not_told(cx: &mut TestAppContext) {
    use sheprd_client::protocol::AgentStatus;
    let view = cx.new(Smoke::new);
    view.update(cx, |this, cx| {
        this.notifications.policy.route = Route::Toast;
        let target = current_target(this);
        let status = |this: &mut Smoke, status| {
            let inbox = &this.terminal.link.inbox;
            let mut live = inbox.lock().unwrap_or_else(|e| e.into_inner());
            let mut snapshot = live.snapshot.as_deref().cloned();
            for agent in snapshot.iter_mut().flat_map(|s| &mut s.agents) {
                agent.agent_status = status;
            }
            live.snapshot = snapshot.map(std::sync::Arc::new);
        };
        let finished = |this: &mut Smoke, cx: &mut Context<Smoke>| {
            let live = ready_live();
            let received = Instant::now() - Duration::from_secs(2);
            let event = Event::capture(&live, semantic(&live), received)
                .unwrap_or_else(|e| panic!("capture: {e:?}"));
            let waiting = &mut this.notifications.waiting;
            waiting.push_back((event, target.clone()));
            this.collect_notifications(cx);
            let state = &this.notifications;
            assert!(state.waiting.is_empty());
            (state.toast.is_some(), state.posted.len())
        };
        status(this, AgentStatus::Working);
        assert_eq!(finished(this, cx), (false, 0));
        status(this, AgentStatus::Done);
        assert_eq!(finished(this, cx), (true, 1));
        this.collect_notifications(cx);
        assert_eq!(
            this.notifications.posted.len(),
            1,
            "it stays while it is true"
        );
        status(this, AgentStatus::Working);
        this.collect_notifications(cx);
        assert!(this.notifications.toast.is_none());
        assert!(this.notifications.posted.is_empty());
        // One that needs the person stays although the agent works.
        this.notifications.posted.push_back(Posted {
            tag: "attention".into(),
            target: target.clone(),
            received: Instant::now(),
            with: Vec::new(),
        });
        this.collect_notifications(cx);
        assert_eq!(this.notifications.posted.len(), 1);
    });
}

/// "2 agents finished" stays while one of them works again, and one that
/// the system was not given yet is never sent.
#[gpui::test]
fn issue_1021_a_joined_finish_stays_for_the_other_agents(cx: &mut TestAppContext) {
    let view = cx.new(Smoke::new);
    view.update(cx, |this, cx| {
        this.notifications.policy.route = Route::System;
        let target = current_target(this);
        let working = |this: &mut Smoke, on: bool| {
            let inbox = &this.terminal.link.inbox;
            let mut live = inbox.lock().unwrap_or_else(|e| e.into_inner());
            let mut snapshot = live.snapshot.as_deref().cloned();
            for agent in snapshot.iter_mut().flat_map(|s| &mut s.agents) {
                agent.agent_status = if on {
                    AgentStatus::Working
                } else {
                    AgentStatus::Done
                };
            }
            live.snapshot = snapshot.map(std::sync::Arc::new);
        };
        for others in [false, true] {
            this.notifications.invalidate();
            // The system still has an earlier request.
            this.notifications.sending = true;
            working(this, false);
            if others {
                let now = Instant::now();
                let state = &mut this.notifications;
                state.join(Topic::Finished, target.herdr, "another agent", now);
            }
            let live = ready_live();
            let received = Instant::now() - Duration::from_secs(2);
            let event = Event::capture(&live, semantic(&live), received)
                .unwrap_or_else(|e| panic!("capture: {e:?}"));
            let waiting = &mut this.notifications.waiting;
            waiting.push_back((event, target.clone()));
            this.collect_notifications(cx);
            assert_eq!(this.notifications.outbox.len(), 1);
            working(this, true);
            this.collect_notifications(cx);
            let left = usize::from(others);
            assert_eq!(this.notifications.outbox.len(), left);
            assert_eq!(this.notifications.posted.len(), left);
        }
    });
}
