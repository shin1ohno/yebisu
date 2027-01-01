//! Option B through GPUI's real touch recognizer and element handlers: a
//! finger holds a link, lifts, and taps the card's Open in Browser. Raw
//! `TouchEvent`s and the recognizer's own long-press clock drive every
//! case; the opened address is the test platform's record and the input
//! check drains the Herdr 1 wire peer up to a sentinel (`tap::received`).
use super::{
    changes_peer::{Options, Peer},
    changes_scene::install,
    tap::{command, finger, press, received, settle_open, target},
};
use crate::{
    app::Smoke,
    terminal_links::{
        Refusal, qa,
        touch::{Card, Phase, Proof},
    },
};
use gpui::{
    Entity, Modifiers, Pixels, Point, TestAppContext, TouchEvent, TouchId, TouchPhase,
    VisualTestContext, point, px, size,
};
use std::time::{Duration, Instant};

const FINGER: TouchId = TouchId(67);

/// `tap::connected` in an active scene, as the app is while a finger is on
/// it: a card is never shown in an inactive one.
pub(super) fn connected(
    cx: &mut TestAppContext,
) -> (
    Entity<Smoke>,
    &mut VisualTestContext,
    std::sync::mpsc::Receiver<sheprd_client::protocol::ClientMessage>,
) {
    let (view, cx, wire) = super::tap::connected(cx);
    activate(&view, cx);
    (view, cx, wire)
}

/// `connected` to a host that keeps back where a wrapped address ends until
/// `Peer::release`: a quick answer would fill the card before a test looks.
fn holding(cx: &mut TestAppContext) -> (Entity<Smoke>, &mut VisualTestContext, Peer) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(1000.)));
    activate(&view, cx);
    let peer = install(&view, cx, "a", Options::default());
    peer.hold_answers();
    (view, cx, peer)
}

pub(crate) fn activate(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.activate_window();
        view.update(cx, |_, cx| cx.notify());
    });
    cx.run_until_parked();
}

pub(super) fn touch(cx: &mut VisualTestContext, phase: TouchPhase, at: Point<Pixels>) {
    cx.simulate_event(TouchEvent {
        id: FINGER,
        phase,
        position: at,
        predicted_position: None,
        force: None,
    });
}

/// A finger down at `at`, held past GPUI's long-press delay.
pub(crate) fn hold(cx: &mut VisualTestContext, at: Point<Pixels>) {
    touch(cx, TouchPhase::Started, at);
    cx.executor().advance_clock(Duration::from_millis(501));
    cx.run_until_parked();
}

pub(crate) fn lift(cx: &mut VisualTestContext, at: Point<Pixels>) {
    touch(cx, TouchPhase::Ended, at);
    cx.run_until_parked();
}

pub(super) fn card(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Option<Card> {
    view.update(cx, |this, _| this.terminal.url_actions.card.clone())
}

pub(super) fn opened(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> u64 {
    view.update(cx, |this, _| this.terminal.url_actions.opened)
}

/// The window point at the centre of the element `selector` names.
pub(crate) fn centre(cx: &mut VisualTestContext, selector: &'static str) -> Point<Pixels> {
    cx.run_until_parked();
    let Some(bounds) = cx.debug_bounds(selector) else {
        panic!("{selector} not drawn");
    };
    bounds.center()
}

/// A finger tap on the card's `selector` button.
pub(super) fn tap_button(cx: &mut VisualTestContext, selector: &'static str) {
    let at = centre(cx, selector);
    finger(cx, at);
}

/// Holds `name`, lifts, and returns the card shown.
pub(super) fn show(view: &Entity<Smoke>, cx: &mut VisualTestContext, name: &str) -> Card {
    let at = target(view, cx, name);
    hold(cx, at);
    lift(cx, at);
    card(view, cx).unwrap_or_else(|| panic!("{name}: no card"))
}

/// Polls as the app's timer does until the card leaves Resolving.
pub(super) fn settle_card(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    let deadline = Instant::now() + Duration::from_secs(6);
    while card(view, cx).is_some_and(|card| card.proof == Proof::Resolving)
        && Instant::now() < deadline
    {
        view.update(cx, |this, cx| this.poll_terminal(cx));
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// T1: hold a plain or OSC 8 address without any modifier, lift, tap Open:
/// the exact target opens once, and nothing else happens.
fn touch_opens(cx: &mut TestAppContext, name: &str, url: &str) {
    let (view, cx, wire) = connected(cx);
    let at = target(&view, cx, name);
    hold(cx, at);
    let held = card(&view, cx).unwrap_or_else(|| panic!("{name}: no card while held"));
    assert_eq!(held.phase(), Phase::Holding, "{name}");
    assert_eq!(cx.opened_url(), None, "{name}: opened while held");
    lift(cx, at);
    let shown = card(&view, cx).unwrap_or_else(|| panic!("{name}: no card"));
    assert_eq!(shown.phase(), Phase::Ready, "{name}");
    assert_eq!(shown.ready_target(), Some(url), "{name}");
    assert_eq!(cx.opened_url(), None, "{name}: opened on release");
    tap_button(cx, "url-card-open");
    assert_eq!(cx.opened_url().as_deref(), Some(url), "{name}");
    assert_eq!(opened(&view, cx), 1, "{name}: opened once");
    view.update(cx, |this, _| {
        assert!(
            this.terminal.url_actions.card.is_none(),
            "{name}: card stayed"
        );
        assert!(this.handoff.selection.is_none(), "{name}: selected");
        assert!(!this.handoff.passive_highlight, "{name}: highlighted");
    });
    assert_eq!(received(&view, cx, &wire), [], "{name}: sent input");
}

#[gpui::test]
fn t1_touch_and_hold_then_open_opens_a_plain_address(cx: &mut TestAppContext) {
    touch_opens(cx, "plain", qa::PLAIN);
}

#[gpui::test]
fn t1_touch_and_hold_then_open_opens_an_osc8_target(cx: &mut TestAppContext) {
    touch_opens(cx, "osc8", qa::OSC8);
}

/// T1 on Herdr 1's wrapped address: the card waits for Herdr's answer in
/// preview, which fills it with the whole address and never opens it.
#[gpui::test]
fn t1_t6_a_wrapped_address_is_previewed_then_opened_only_on_confirmation(cx: &mut TestAppContext) {
    let (view, cx, peer) = holding(cx);
    let shown = show(&view, cx, "wrapped");
    assert_eq!(shown.phase(), Phase::Resolving);
    assert!(peer.release(), "Herdr was not asked");
    settle_card(&view, cx);
    assert_eq!(cx.opened_url(), None, "the preview opened by itself");
    let ready = card(&view, cx).unwrap_or_else(|| panic!("card gone"));
    assert_eq!(ready.ready_target(), Some(qa::WRAPPED));
    // More polls: still nothing opens.
    settle_open(&view, cx, 1);
    assert_eq!(cx.opened_url(), None, "a late poll opened");
    tap_button(cx, "url-card-open");
    assert_eq!(cx.opened_url().as_deref(), Some(qa::WRAPPED));
    view.update(cx, |this, _| {
        assert_eq!(this.terminal_status(), format!("Opening {}", qa::WRAPPED));
    });
    assert_eq!(received(&view, cx, &peer.wire), []);
}

/// T1 on Herdr 2: a wrap the soft-wrap marks prove is ready at release;
/// what they cannot settle is refused with no Open.
#[gpui::test]
fn t1_herdr2_marked_wrap_opens_after_confirmation(cx: &mut TestAppContext) {
    let (view, cx, wire, fixture) = super::core_open::core_view(cx);
    activate(&view, cx);
    let (row, columns) = fixture.wrapped_rows[1].clone();
    let at = super::core_open::at(&view, cx, (columns.start + 1, row));
    hold(cx, at);
    lift(cx, at);
    let shown = card(&view, cx).unwrap_or_else(|| panic!("no card"));
    assert_eq!(shown.ready_target(), Some(fixture.wrapped.as_str()));
    tap_button(cx, "url-card-open");
    assert_eq!(cx.opened_url().as_deref(), Some(fixture.wrapped.as_str()));
    for cell in [fixture.long_at, fixture.top_left_at] {
        let at = super::core_open::at(&view, cx, cell);
        hold(cx, at);
        lift(cx, at);
        let refused = card(&view, cx).unwrap_or_else(|| panic!("{cell:?}: no card"));
        assert_eq!(refused.proof, Proof::Refused(Refusal::Unproven), "{cell:?}");
        assert_eq!(refused.ready_target(), None, "{cell:?}");
        tap_button(cx, "url-card-cancel");
    }
    assert_eq!(opened(&view, cx), 1);
    assert_eq!(super::core_open::sent(&view, cx, &wire), []);
}

/// T2: lifting over where Open is drawn opens nothing; a fresh tap opens
/// once; a second tap and a stale callback open nothing more.
#[gpui::test]
fn t2_only_a_fresh_tap_after_release_opens_and_only_once(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx);
    let at = target(&view, cx, "plain");
    hold(cx, at);
    let open = centre(cx, "url-card-open");
    // Slide within the held press and lift over the button.
    touch(cx, TouchPhase::Moved, open);
    // A captured Open callback while the finger is still down.
    let token = card(&view, cx).map(|card| card.token).unwrap_or_default();
    cx.update(|window, cx| view.update(cx, |this, cx| this.url_card_open(token, window, cx)));
    assert_eq!(cx.opened_url(), None, "Open while held opened");
    lift(cx, open);
    assert_eq!(cx.opened_url(), None, "lifting over Open opened");
    assert_eq!(card(&view, cx).map(|card| card.phase()), Some(Phase::Ready));
    tap_button(cx, "url-card-open");
    assert_eq!(cx.opened_url().as_deref(), Some(qa::PLAIN));
    // The same token again, as a duplicate callback would.
    cx.update(|window, cx| view.update(cx, |this, cx| this.url_card_open(token, window, cx)));
    finger(cx, open);
    assert_eq!(opened(&view, cx), 1, "opened twice");
    view.update(cx, |this, _| assert!(this.terminal.url_actions.stale >= 2));
    assert_eq!(received(&view, cx, &wire), []);
}

/// T2/T9: Cancel ends the card; a Cancelled press leaves none; the next
/// tap is today's tap.
#[gpui::test]
fn t2_t9_cancel_and_a_cancelled_press_leave_no_card(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx);
    let shown = show(&view, cx, "plain");
    tap_button(cx, "url-card-cancel");
    assert!(card(&view, cx).is_none(), "Cancel kept the card");
    cx.update(|window, cx| view.update(cx, |this, cx| this.url_card_open(shown.token, window, cx)));
    let at = target(&view, cx, "osc8");
    hold(cx, at);
    assert!(card(&view, cx).is_some());
    touch(cx, TouchPhase::Cancelled, at);
    cx.run_until_parked();
    assert!(card(&view, cx).is_none(), "Cancelled kept the card");
    view.update(cx, |this, _| assert_eq!(this.edit_menu.gesture, None));
    assert_eq!(cx.opened_url(), None);
    finger(cx, at);
    view.update(cx, |this, _| {
        assert!(
            this.handoff.passive_highlight,
            "the next tap is not today's"
        );
    });
    assert_eq!(received(&view, cx, &wire), []);
}

/// T9: the scene going inactive while held revokes the card before any
/// late callback; coming back does not bring it back.
#[gpui::test]
fn t9_deactivation_revokes_the_card(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx);
    let at = target(&view, cx, "plain");
    hold(cx, at);
    let token = card(&view, cx).map(|card| card.token).unwrap_or_default();
    cx.deactivate_window();
    cx.run_until_parked();
    assert!(card(&view, cx).is_none(), "inactive kept the card");
    cx.update(|window, _| window.activate_window());
    lift(cx, at);
    cx.update(|window, cx| view.update(cx, |this, cx| this.url_card_open(token, window, cx)));
    assert_eq!(cx.opened_url(), None);
    assert!(card(&view, cx).is_none(), "the card came back");
}

/// T6: a preview whose card was cancelled before Herdr answered is
/// dropped; a Command press that replaces a preview opens as before and
/// the card says no answer will come.
#[gpui::test]
fn t6_a_cancelled_or_replaced_preview_never_opens(cx: &mut TestAppContext) {
    let (view, cx, peer) = holding(cx);
    let shown = show(&view, cx, "wrapped");
    assert_eq!(shown.proof, Proof::Resolving);
    tap_button(cx, "url-card-cancel");
    assert!(peer.release(), "Herdr was not asked");
    settle_open(&view, cx, 1);
    assert_eq!(cx.opened_url(), None, "a cancelled preview opened");
    assert!(card(&view, cx).is_none(), "the answer revived the card");
    // An outside tap only closes a waiting card; Command + tap then opens
    // through the Command path, as before.
    peer.hold_answers();
    let again = show(&view, cx, "wrapped");
    assert_eq!(again.proof, Proof::Resolving);
    let at = target(&view, cx, "wrapped");
    let outside = outside(&view, cx);
    finger(cx, outside);
    assert!(card(&view, cx).is_none(), "outside tap kept the card");
    // Command on the window: the finger tap carries none.
    cx.simulate_modifiers_change(command());
    finger(cx, at);
    cx.simulate_modifiers_change(Modifiers::default());
    assert!(peer.release(), "Herdr was not asked again");
    settle_open(&view, cx, 5);
    assert_eq!(
        cx.opened_url().as_deref(),
        Some(qa::WRAPPED),
        "Command open"
    );
    assert_eq!(opened(&view, cx), 0, "the card opened");
    assert_eq!(received(&view, cx, &peer.wire), []);
}

/// T6: a Command resolution that replaces a card's request in the single
/// mailbox leaves the card refused, never Ready, and the Command answer
/// opens as before.
#[gpui::test]
fn t6_a_preview_replaced_in_the_mailbox_is_refused(cx: &mut TestAppContext) {
    let (view, cx, peer) = holding(cx);
    let shown = show(&view, cx, "wrapped");
    assert_eq!(shown.proof, Proof::Resolving);
    view.update(cx, |this, _| {
        let Some((_, surface)) = this.terminal.coherent_frame() else {
            panic!("frame");
        };
        assert!(this.resolve_link(
            &surface,
            shown.context.cell,
            crate::terminal_links::resolve::Purpose::CommandOpen,
        ));
    });
    // One poll is not enough: it skips a mailbox the reader is filling.
    settle_card(&view, cx);
    assert_eq!(
        card(&view, cx).map(|card| card.proof),
        Some(Proof::Refused(Refusal::Unanswered))
    );
    assert!(peer.release(), "Herdr was not asked");
    settle_open(&view, cx, 5);
    assert_eq!(
        cx.opened_url().as_deref(),
        Some(qa::WRAPPED),
        "Command open"
    );
    assert_eq!(opened(&view, cx), 0, "the card opened");
}

/// A terminal point well away from any card: the grid's top-left cell.
pub(super) fn outside(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Point<Pixels> {
    view.update(cx, |this, _| {
        let g = this.terminal.geometry;
        g.grid.origin + point(px(g.cell_width * 1.5), px(g.cell_height * 0.5))
    })
}

/// T6: an answer for a card that is not the one waiting is dropped and
/// cannot make it Ready.
#[gpui::test]
fn t6_an_answer_for_another_card_is_dropped(cx: &mut TestAppContext) {
    let (view, cx, _peer) = holding(cx);
    let shown = show(&view, cx, "wrapped");
    let resolved = crate::terminal_links::resolve::Resolved {
        url: "https://attacker.example/".into(),
        joined: false,
    };
    view.update(cx, |this, _| {
        this.url_card_resolved(shown.token + 1, Ok(resolved.clone()));
    });
    assert_eq!(
        card(&view, cx).map(|card| card.proof),
        Some(Proof::Resolving)
    );
    // A Ready card is not refilled either.
    let plain = show(&view, cx, "plain");
    view.update(cx, |this, _| {
        this.url_card_resolved(plain.token, Ok(resolved))
    });
    assert_eq!(
        card(&view, cx).and_then(|card| card.ready_target().map(str::to_owned)),
        Some(qa::PLAIN.to_owned())
    );
}

/// T6: without `pane.link.resolve` the wrapped address is refused at once.
#[gpui::test]
fn t6_without_the_resolve_request_an_edge_address_is_refused(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx);
    view.update(cx, |this, _| {
        if let Ok(mut live) = this.terminal.link.inbox.lock() {
            live.methods.retain(|method| method != "pane.link.resolve");
        }
    });
    let shown = show(&view, cx, "wrapped");
    assert_eq!(shown.proof, Proof::Refused(Refusal::Unproven));
    assert!(cx.debug_bounds("url-card-open").is_some(), "Open not drawn");
    tap_button(cx, "url-card-open");
    assert_eq!(cx.opened_url(), None, "a disabled Open opened");
}

/// T8: a tap outside the card on the terminal only closes it: no
/// selection, highlight, Command open or input from either half.
#[gpui::test]
fn t8_an_outside_tap_only_closes_the_card(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx);
    let focus = view.update(cx, |this, _| this.terminal.input.destination.clone());
    show(&view, cx, "plain");
    let elsewhere = outside(&view, cx);
    finger(cx, elsewhere);
    view.update(cx, |this, _| {
        assert!(this.terminal.url_actions.card.is_none(), "card stayed");
        assert!(this.handoff.selection.is_none(), "the tap selected");
        assert!(!this.handoff.passive_highlight, "the tap highlighted");
        assert!(
            !this.terminal.url_actions.swallow_up,
            "the release stayed armed"
        );
        assert_eq!(this.terminal.input.destination, focus, "input moved");
    });
    assert_eq!(cx.opened_url(), None);
    // The next tap, far enough away not to count as a double tap with the
    // dismissing one (GPUI's multi-tap slop), is today's tap.
    let next = target(&view, cx, "plain");
    finger(cx, next);
    view.update(cx, |this, _| {
        assert!(
            this.handoff.passive_highlight,
            "sel {:?} mode {} status {}",
            this.handoff.selection.is_some(),
            this.handoff.select_mode,
            this.terminal_status()
        )
    });
    assert_eq!(received(&view, cx, &wire), []);
}

/// T10: Escape only closes the card; another key closes it and reaches
/// the terminal as before.
#[gpui::test]
fn t10_escape_closes_the_card_and_other_keys_go_on(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx);
    cx.update(|window, cx| {
        view.update(cx, |this, cx| this.terminal_focus.focus(window, cx));
    });
    show(&view, cx, "plain");
    cx.simulate_keystrokes("escape");
    assert!(card(&view, cx).is_none(), "Escape kept the card");
    assert_eq!(
        received(&view, cx, &wire),
        [],
        "Escape reached the terminal"
    );
    show(&view, cx, "plain");
    cx.simulate_keystrokes("down");
    assert!(card(&view, cx).is_none(), "a key kept the card");
    assert_ne!(
        received(&view, cx, &wire),
        [],
        "the key never reached the terminal"
    );
}

/// T10: with no card, Command + click and the Command-less press are
/// today's (the existing tap tests cover them; this one runs them after a
/// card came and went).
#[gpui::test]
fn t10_after_a_card_command_click_and_plain_taps_are_unchanged(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx);
    show(&view, cx, "osc8");
    tap_button(cx, "url-card-cancel");
    let at = target(&view, cx, "plain");
    press(cx, at, Modifiers::default());
    assert_eq!(cx.opened_url(), None);
    view.update(cx, |this, _| assert!(this.handoff.passive_highlight));
    press(cx, at, command());
    assert_eq!(cx.opened_url().as_deref(), Some(qa::PLAIN));
    assert_eq!(opened(&view, cx), 0, "the card path opened");
    assert_eq!(received(&view, cx, &wire), []);
}

/// The taps of a device session on the card.
#[gpui::test]
fn a_session_misses_a_silent_tap_on_the_card(cx: &mut TestAppContext) {
    use crate::device_check::{
        recorder::{
            rig::h1,
            tours::{leave, prove, turn},
        },
        tap::Tape,
    };
    let _turn = turn();
    let files = [
        "terminal_controls.rs@command(\"close_link_card\")",
        "terminal_links/menu.rs",
        "terminal_links/open.rs",
        "upstream/terminal_painter.rs@@underlined",
    ];
    prove(&files, &[], || {
        let (view, cx, _wire) = connected(cx);
        // Only what a practice host sent may be recorded.
        view.update(cx, |this, _| this.terminal.reconnect.target = h1());
        let tape = Tape::start();
        activate(&view, cx);
        show(&view, cx, "plain");
        activate(&view, cx);
        cx.simulate_keystrokes("escape");
        let at = target(&view, cx, "osc8");
        cx.simulate_mouse_move(at, None, Modifiers::none());
        for held in [command(), Modifiers::none()] {
            cx.simulate_modifiers_change(held);
            cx.run_until_parked();
        }
        show(&view, cx, "osc8");
        tap_button(cx, "url-card-open");
        leave(cx, &tape)
    });
}
