//! A held arrow of the compact row (review 9912453374), through GPUI's real
//! recognizer for a finger and its mouse dispatch for a pointer.
use super::{
    Action,
    tests::{float_keyboard, install, never_zoom, set_insets, wait_for_terminal},
};
use crate::{app::Smoke, mock_peer};
use gpui::{
    Entity, Modifiers, MouseButton, Pixels, Point, TestAppContext, TouchEvent, TouchId, TouchPhase,
    VisualTestContext, point, px, size,
};
use sheprd_client::protocol::{ClientKeyCode, ClientKeyKind, ClientMessage, ClientPaneInputEvent};
use std::{
    sync::mpsc::Receiver,
    time::{Duration, Instant},
};

const LEFT: &str = "key-band-left";

#[derive(Clone, Copy, Debug, PartialEq)]
enum By {
    Finger,
    Pointer,
}

fn compact(
    cx: &mut TestAppContext,
) -> (
    Entity<Smoke>,
    &mut VisualTestContext,
    Receiver<ClientMessage>,
) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(900.)));
    let (client, replies) =
        mock_peer::connect_recorded(1).unwrap_or_else(|error| panic!("{error}"));
    view.update(cx, |app, _| install(app, client));
    wait_for_terminal(&view, cx);
    never_zoom(&view, cx);
    cx.simulate_resize(size(px(340.), px(900.)));
    cx.run_until_parked();
    float_keyboard(&view, cx);
    wait_for_terminal(&view, cx);
    cx.update(|window, cx| {
        view.update(cx, |app, cx| app.terminal_focus.focus(window, cx));
    });
    // The arrows are past the right edge of the scrolling row.
    let away = center(cx).x - px(170.);
    let position = cx
        .debug_bounds("key-band-esc")
        .unwrap_or_else(|| panic!("the compact row is absent"))
        .center();
    cx.simulate_event(gpui::ScrollEvent {
        position,
        delta: gpui::ScrollDelta::Pixels(point(-away, px(0.))),
        modifiers: Modifiers::none(),
        touch_phase: TouchPhase::Started,
        source: gpui::ScrollSource::Touch,
    });
    cx.run_until_parked();
    let shown = center(cx).x;
    assert!(shown > px(24.) && shown < px(316.), "{LEFT} is at {shown}");
    lefts(&view, cx, &replies);
    (view, cx, replies)
}

fn center(cx: &mut VisualTestContext) -> Point<Pixels> {
    cx.debug_bounds(LEFT)
        .unwrap_or_else(|| panic!("{LEFT} is absent"))
        .center()
}

fn touch(cx: &mut VisualTestContext, phase: TouchPhase, position: Point<Pixels>) {
    cx.simulate_event(TouchEvent {
        id: TouchId(9),
        phase,
        position,
        predicted_position: None,
        force: None,
    });
    cx.run_until_parked();
}

fn down(cx: &mut VisualTestContext, by: By, at: Point<Pixels>) {
    match by {
        By::Finger => touch(cx, TouchPhase::Started, at),
        By::Pointer => {
            cx.simulate_mouse_move(at, None, Modifiers::default());
            cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
        }
    }
}

fn drag(cx: &mut VisualTestContext, by: By, at: Point<Pixels>) {
    match by {
        By::Finger => touch(cx, TouchPhase::Moved, at),
        By::Pointer => cx.simulate_mouse_move(at, Some(MouseButton::Left), Modifiers::default()),
    }
}

fn up(cx: &mut VisualTestContext, by: By, at: Point<Pixels>) {
    match by {
        By::Finger => touch(cx, TouchPhase::Ended, at),
        By::Pointer => cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default()),
    }
}

fn pass(cx: &mut VisualTestContext, ms: u64) {
    cx.executor().advance_clock(Duration::from_millis(ms));
    cx.run_until_parked();
}

/// The Left presses the peer got since the last call; any other input fails.
/// An Escape after them says that all of them arrived, however slow the
/// machine is.
fn lefts(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    replies: &Receiver<ClientMessage>,
) -> usize {
    let key = |event: &ClientPaneInputEvent, wanted: ClientKeyCode| {
        matches!(event, ClientPaneInputEvent::Key {
            code, kind: ClientKeyKind::Press, modifiers: 0, ..
        } if *code == wanted)
    };
    wait_for_terminal(view, cx);
    view.update_in(cx, |app, window, cx| {
        app.press_key(Action::Key("escape"), true, window, cx);
    });
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut count = 0;
    loop {
        view.update(cx, |app, cx| app.poll_terminal(cx));
        let events = match replies.recv_timeout(Duration::from_millis(20)) {
            Ok(ClientMessage::ClientShellPaneInput { events, .. }) => events,
            _ => Vec::new(),
        };
        for event in events {
            if key(&event, ClientKeyCode::Esc) {
                return count;
            }
            assert!(key(&event, ClientKeyCode::Left), "{event:?}");
            count += 1;
        }
        assert!(Instant::now() < deadline, "no Escape after {count}");
    }
}

#[gpui::test]
fn review_9912453374_a_held_arrow_repeats_until_it_is_let_go(cx: &mut TestAppContext) {
    let (view, cx, replies) = compact(cx);
    let at = center(cx);
    for by in [By::Finger, By::Pointer] {
        down(cx, by, at);
        // GPUI counts a finger's half second from the real time of its touch.
        pass(cx, 400);
        assert_eq!(
            lefts(&view, cx, &replies),
            0,
            "{by:?}: before half a second"
        );
        pass(cx, 101);
        assert_eq!(lefts(&view, cx, &replies), 1, "{by:?}: at half a second");
        for _ in 0..3 {
            pass(cx, 100);
        }
        assert_eq!(
            lefts(&view, cx, &replies),
            3,
            "{by:?}: every tenth of a second"
        );
        up(cx, by, at);
        pass(cx, 1000);
        assert_eq!(lefts(&view, cx, &replies), 0, "{by:?}: after the release");
    }
}

#[gpui::test]
fn review_9912453374_a_tap_sends_one_arrow_and_a_swipe_none(cx: &mut TestAppContext) {
    let (view, cx, replies) = compact(cx);
    let at = center(cx);
    for by in [By::Finger, By::Pointer] {
        down(cx, by, at);
        pass(cx, 100);
        up(cx, by, at);
        pass(cx, 1000);
        assert_eq!(lefts(&view, cx, &replies), 1, "{by:?}: a quick tap");
    }
    down(cx, By::Finger, at);
    for step in 1..=4 {
        drag(cx, By::Finger, at - point(px(10. * step as f32), px(0.)));
    }
    pass(cx, 1000);
    up(cx, By::Finger, at - point(px(40.), px(0.)));
    pass(cx, 1000);
    assert_eq!(lefts(&view, cx, &replies), 0, "a sideways swipe");
}

/// Without a keyboard the row's keys need no focus (`press_compact_key`),
/// whether they are tapped or held.
#[gpui::test]
fn a_held_arrow_needs_no_focus_without_a_keyboard(cx: &mut TestAppContext) {
    let (view, cx, replies) = compact(cx);
    set_insets(&view, cx, 0., false);
    wait_for_terminal(&view, cx);
    cx.update(|window, cx| view.update(cx, |app, cx| app.focus.focus(window, cx)));
    cx.run_until_parked();
    let at = center(cx);
    down(cx, By::Finger, at);
    pass(cx, 501);
    pass(cx, 100);
    up(cx, By::Finger, at);
    pass(cx, 1000);
    assert_eq!(lefts(&view, cx, &replies), 2);
}

#[gpui::test]
fn review_9912453374_leaving_the_key_ends_the_repeat(cx: &mut TestAppContext) {
    let (view, cx, replies) = compact(cx);
    let at = center(cx);
    let away = at - point(px(0.), px(200.));
    for by in [By::Finger, By::Pointer] {
        down(cx, by, at);
        pass(cx, 501);
        assert_eq!(lefts(&view, cx, &replies), 1, "{by:?}: held");
        drag(cx, by, away);
        pass(cx, 1000);
        up(cx, by, away);
        pass(cx, 1000);
        assert_eq!(
            lefts(&view, cx, &replies),
            0,
            "{by:?}: after leaving the key"
        );
    }
}

#[gpui::test]
fn review_9912453374_the_repeat_never_follows_the_input_elsewhere(cx: &mut TestAppContext) {
    let (view, cx, replies) = compact(cx);
    let at = center(cx);
    down(cx, By::Finger, at);
    pass(cx, 501);
    assert_eq!(lefts(&view, cx, &replies), 1, "held");
    // The input moves on (a switch, a new connection) under a held finger.
    view.update(cx, |app, _| {
        let Some(destination) = app.terminal.input.destination.as_mut() else {
            panic!("no input destination");
        };
        destination.epoch += 1;
    });
    pass(cx, 100);
    pass(cx, 1000);
    assert_eq!(
        lefts(&view, cx, &replies),
        0,
        "after the destination changed"
    );
    up(cx, By::Finger, at);

    wait_for_terminal(&view, cx);
    down(cx, By::Finger, at);
    pass(cx, 501);
    assert_eq!(lefts(&view, cx, &replies), 1, "held again");
    // A wider window has no compact row: the key is gone, not let go.
    cx.simulate_resize(size(px(1200.), px(900.)));
    cx.run_until_parked();
    assert!(cx.debug_bounds(LEFT).is_none(), "fixture: the row is gone");
    pass(cx, 1000);
    assert_eq!(lefts(&view, cx, &replies), 0, "after the key went away");
}

/// Issue 2156 in a narrow window: the app leaves with a finger or a pointer on
/// the arrow, and its end never arrives. The arrow stops there and stays
/// stopped after the return, until it is pressed again.
#[gpui::test]
fn issue_2156_a_held_compact_arrow_stops_when_the_app_leaves(cx: &mut TestAppContext) {
    use gpui::AppLifecyclePhase as Phase;
    let (view, cx, replies) = compact(cx);
    let at = center(cx);
    let enter = |cx: &mut VisualTestContext, phase: Phase| {
        view.update(cx, |app, cx| app.lifecycle(phase, cx));
    };
    for by in [By::Finger, By::Pointer] {
        // Before the first repeat, and between two.
        for (held, sent) in [(400, 0), (501, 1)] {
            down(cx, by, at);
            pass(cx, held);
            assert_eq!(lefts(&view, cx, &replies), sent, "{by:?}: held");
            enter(cx, Phase::Inactive);
            enter(cx, Phase::Active);
            pass(cx, 3000);
            let after = lefts(&view, cx, &replies);
            assert_eq!(after, 0, "{by:?}: gone after {held} ms");
            up(cx, by, at);
            pass(cx, 1000);
            lefts(&view, cx, &replies);
        }
        down(cx, by, at);
        pass(cx, 501);
        assert_eq!(lefts(&view, cx, &replies), 1, "{by:?}: pressed again");
        up(cx, by, at);
        pass(cx, 1000);
        assert_eq!(lefts(&view, cx, &replies), 0, "{by:?}: let go");
    }
}

/// iPadOS stops an app that is away: its timers run out only as it is back,
/// and GPUI offers the long press of the old touch then. That press reaches
/// back to before the return, so it is over as well.
#[gpui::test]
fn issue_2156_a_long_press_from_before_the_return_is_over(cx: &mut TestAppContext) {
    use gpui::AppLifecyclePhase as Phase;
    let (view, cx, _replies) = compact(cx);
    view.update(cx, |app, cx| app.lifecycle(Phase::Inactive, cx));
    cx.executor().advance_clock(Duration::from_secs(5));
    view.update(cx, |app, cx| app.lifecycle(Phase::Active, cx));
    let returned = cx.executor().now();
    view.read_with(cx, |app, _| {
        assert!(app.left_since(returned - Duration::from_millis(450)));
        assert!(!app.left_since(returned + Duration::from_millis(1)));
    });
}
