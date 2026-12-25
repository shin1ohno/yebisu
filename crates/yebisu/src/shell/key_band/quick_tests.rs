//! The status bar's keys for a finger while the software keyboard is down,
//! with raw touches through GPUI's recognizer, to what the peer receives.
use super::{
    bar_tests::down,
    tests::{float_keyboard, install, press_row_key, received, set_insets, wait_for_terminal},
    *,
};
use crate::{handoff_view::touch_selection_fixture::touch, mock_peer};
use gpui::{Entity, Pixels, Point, TestAppContext, TouchPhase, VisualTestContext, size};
use sheprd_client::protocol::{ClientKeyCode, ClientMessage, ClientPaneInputEvent};
use std::{
    sync::mpsc::Receiver,
    time::{Duration, Instant},
};

type Replies = Receiver<ClientMessage>;

/// A connected terminal in a window `width` wide, without any keyboard.
fn bare(cx: &mut TestAppContext, width: f32) -> (Entity<Smoke>, &mut VisualTestContext, Replies) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(width), px(1032.)));
    let (client, replies) =
        mock_peer::connect_recorded(1).unwrap_or_else(|error| panic!("{error}"));
    view.update(cx, |app, _| install(app, client));
    wait_for_terminal(&view, cx);
    set_insets(&view, cx, 0., false);
    wait_for_terminal(&view, cx);
    (view, cx, replies)
}

fn bounds(cx: &mut VisualTestContext, id: &'static str) -> gpui::Bounds<Pixels> {
    cx.debug_bounds(id).unwrap_or_else(|| panic!("no {id}"))
}

fn tap(cx: &mut VisualTestContext, at: Point<Pixels>) {
    touch(cx, 7, TouchPhase::Started, at);
    touch(cx, 7, TouchPhase::Ended, at);
    cx.run_until_parked();
}

/// Every pane input that has arrived when `esc` arrives after it.
fn sent(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    replies: &Replies,
) -> Vec<ClientPaneInputEvent> {
    press_row_key(view, cx, "esc");
    let mut events = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        // Input that found the connection's queue full waits for the app's
        // next poll, which nothing else runs here.
        view.update(cx, |app, cx| app.poll_terminal(cx));
        match replies.recv_timeout(Duration::from_millis(20)) {
            Ok(ClientMessage::ClientShellPaneInput { events: more, .. }) => events.extend(more),
            Ok(_) => {}
            Err(_) => assert!(Instant::now() < deadline, "no Escape after {events:?}"),
        }
        if events.last() == Some(&down(ClientKeyCode::Esc, 0)) {
            events.pop();
            return events;
        }
    }
}

fn arrow(code: ClientKeyCode) -> ClientPaneInputEvent {
    down(code, 0)
}

/// Issue 1168: one touch answers the question, in a wide and in a compact
/// window, and the software keyboard stays down.
#[gpui::test]
fn issue_1168_enter_answers_without_the_software_keyboard(cx: &mut TestAppContext) {
    for width in [1376., 500., 340., 320.] {
        let (view, cx, replies) = bare(cx, width);
        let (records, recorded) = std::sync::mpsc::sync_channel(1 << 16);
        view.update(cx, |app, _| {
            app.observation = crate::observation::Observation::injected(records);
        });
        let enter = bounds(cx, "status-key-enter");
        assert!(enter.size.height >= px(44.) && enter.size.width >= px(44.));
        // Never over a row of the terminal.
        assert!(enter.top() >= bounds(cx, "shell-terminal").bottom());
        tap(cx, enter.center());
        assert_eq!(received(&replies), down(ClientKeyCode::Enter, 0), "{width}");
        assert_eq!(sent(&view, cx, &replies), [], "{width}: one press");
        assert!(
            !recorded.try_iter().any(|r| r["kind"] == "keyboard-request"),
            "{width}: the software keyboard was asked for"
        );
        assert_eq!(
            view.update_in(cx, |app, window, _| app.key_surface_now(window)),
            bar::Surface::None
        );
    }
}

/// Escape, Tab and each arrow are one touch away too; a compact window has
/// Escape and Tab on its key row.
#[gpui::test]
fn escape_tab_and_the_arrows_are_one_touch(cx: &mut TestAppContext) {
    for (width, keys) in [
        (1376., ["status-key-esc", "status-key-tab"]),
        (340., ["key-band-esc", "key-band-tab"]),
    ] {
        let (_view, cx, replies) = bare(cx, width);
        for (id, code) in [
            (keys[0], ClientKeyCode::Esc),
            (keys[1], ClientKeyCode::Tab),
            ("status-key-up", ClientKeyCode::Up),
            ("status-key-down", ClientKeyCode::Down),
            ("status-key-left", ClientKeyCode::Left),
            ("status-key-right", ClientKeyCode::Right),
        ] {
            let at = bounds(cx, id).center();
            tap(cx, at);
            assert_eq!(received(&replies), arrow(code), "{width} {id}");
        }
        assert_eq!(cx.debug_bounds("status-key-esc").is_some(), width > 600.);
    }
}

/// A tap in the sidebar leaves the terminal without focus. It must not gain
/// it by the press: herdr-uikit raises the keyboard for that.
#[gpui::test]
fn a_press_reaches_a_terminal_without_focus(cx: &mut TestAppContext) {
    let (view, cx, replies) = bare(cx, 1376.);
    cx.update(|window, app| view.update(app, |app, cx| app.focus.focus(window, cx)));
    cx.run_until_parked();
    let focused = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        cx.update(|window, app| view.read(app).terminal_focus.is_focused(window))
    };
    assert!(!focused(&view, cx), "fixture");
    for (id, code) in [
        ("status-key-enter", ClientKeyCode::Enter),
        ("status-key-up", ClientKeyCode::Up),
    ] {
        let at = bounds(cx, id).center();
        tap(cx, at);
        assert_eq!(received(&replies), down(code, 0), "{id}");
        assert!(!focused(&view, cx), "{id} raised the keyboard");
    }
}

/// The keys come and go with the need for them. The terminal keeps its size
/// and Shortcuts its place.
#[gpui::test]
fn the_keys_show_only_while_a_finger_needs_them(cx: &mut TestAppContext) {
    let (view, cx, _replies) = bare(cx, 1376.);
    let shown = |cx: &mut VisualTestContext| cx.debug_bounds("shell-status-keys").is_some();
    assert!(shown(cx), "no keyboard at all");
    let terminal = bounds(cx, "shell-terminal");
    let shortcuts = bounds(cx, "shell-status-shortcuts");

    set_insets(&view, cx, 498., false);
    assert!(!shown(cx), "the software keyboard has Return");
    float_keyboard(&view, cx);
    assert!(!shown(cx), "the floating keyboard has Return");

    // A hardware keyboard has the keys, until a finger is used.
    set_insets(&view, cx, 0., true);
    cx.simulate_keystrokes("a");
    cx.run_until_parked();
    assert!(!shown(cx), "typing on the hardware keyboard");
    assert_eq!(bounds(cx, "shell-terminal"), terminal);
    assert_eq!(bounds(cx, "shell-status-shortcuts"), shortcuts);
    tap(cx, terminal.center());
    assert!(shown(cx), "a finger on the screen");
    assert_eq!(bounds(cx, "shell-terminal"), terminal);
    assert_eq!(bounds(cx, "shell-status-shortcuts"), shortcuts);
    cx.simulate_keystrokes("b");
    cx.run_until_parked();
    assert!(!shown(cx), "typing again");

    set_insets(&view, cx, 0., false);
    assert!(shown(cx));
    view.update(cx, |app, cx| {
        app.terminal.live.connected = false;
        cx.notify();
    });
    cx.run_until_parked();
    assert!(!shown(cx), "a press could not arrive");
}

/// Find has the input: a press would go nowhere.
#[gpui::test]
fn the_keys_go_while_find_is_open(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1376.), px(1032.)));
    let (client, _replies) =
        crate::find::peer::connect_quiet(false).unwrap_or_else(|error| panic!("{error}"));
    view.update(cx, |app, _| install(app, client));
    wait_for_terminal(&view, cx);
    assert!(cx.debug_bounds("shell-status-keys").is_some());
    let deadline = Instant::now() + Duration::from_secs(5);
    while !view.update(cx, |app, cx| {
        app.poll_terminal(cx);
        crate::find_view::available(&app.terminal)
    }) {
        assert!(Instant::now() < deadline, "no Find");
        std::thread::sleep(Duration::from_millis(5));
    }
    view.update_in(cx, |app, window, cx| app.open_find(window, cx));
    cx.run_until_parked();
    assert!(view.read_with(cx, |app, _| app.find.is_some()), "fixture");
    assert!(cx.debug_bounds("shell-status-keys").is_none());
}

/// A narrow bar keeps Enter, and the connection line keeps some room.
#[gpui::test]
fn the_keys_leave_room_for_the_connection(cx: &mut TestAppContext) {
    let (_view, cx, _replies) = bare(cx, 1376.);
    for width in [1376., 1024., 820., 744., 500., 375., 360., 353., 340., 320.] {
        cx.simulate_resize(size(px(width), px(1032.)));
        cx.run_until_parked();
        let keys = bounds(cx, "shell-status-keys");
        assert!(
            keys.right() <= px(width) && keys.left() >= px(96.),
            "{width}"
        );
        assert!(cx.debug_bounds("status-key-enter").is_some(), "{width}");
        if let Some(shortcuts) = cx.debug_bounds("shell-status-shortcuts") {
            assert!(keys.right() <= shortcuts.left(), "{width}");
            assert!(shortcuts.right() <= px(width), "{width}");
        }
    }
}

/// Issue 2082: a swipe that starts on the arrow key sends its arrow at the
/// lift, once, and scrolls nothing.
#[gpui::test]
fn issue_2082_a_swipe_on_the_arrow_key_sends_that_arrow(cx: &mut TestAppContext) {
    let (view, cx, replies) = bare(cx, 1376.);
    let centre = bounds(cx, "status-key-arrows").center();
    for (dx, dy, code) in [
        (0., -60., ClientKeyCode::Up),
        (0., 20., ClientKeyCode::Down),
        (-80., 0., ClientKeyCode::Left),
        (80., 10., ClientKeyCode::Right),
    ] {
        touch(cx, 7, TouchPhase::Started, centre);
        for part in [0.3, 0.7, 1.] {
            let at = centre + point(px(dx * part), px(dy * part));
            touch(cx, 7, TouchPhase::Moved, at);
        }
        touch(cx, 7, TouchPhase::Ended, centre + point(px(dx), px(dy)));
        cx.run_until_parked();
        assert_eq!(sent(&view, cx, &replies), [arrow(code)], "{dx} {dy}");
    }
    // Back on the centre before the lift: the finger changed its mind.
    touch(cx, 7, TouchPhase::Started, centre);
    touch(cx, 7, TouchPhase::Moved, centre + point(px(0.), px(-60.)));
    touch(cx, 7, TouchPhase::Moved, centre);
    touch(cx, 7, TouchPhase::Ended, centre);
    cx.run_until_parked();
    assert_eq!(sent(&view, cx, &replies), []);
}

/// Issue 2082: held, it repeats; lifted, it stops.
#[gpui::test]
fn issue_2082_a_held_arrow_repeats_until_the_lift(cx: &mut TestAppContext) {
    let (view, cx, replies) = bare(cx, 1376.);
    let key = bounds(cx, "status-key-arrows");
    let up = point(key.center().x, key.top() + px(4.));
    let wait = |cx: &mut VisualTestContext, ms: u64| {
        cx.executor().advance_clock(Duration::from_millis(ms));
        cx.run_until_parked();
    };
    touch(cx, 7, TouchPhase::Started, up);
    wait(cx, 490);
    assert_eq!(sent(&view, cx, &replies), []);
    wait(cx, 20);
    for _ in 0..3 {
        wait(cx, 100);
    }
    assert_eq!(
        sent(&view, cx, &replies),
        std::array::from_fn::<_, 4, _>(|_| arrow(ClientKeyCode::Up))
    );
    touch(cx, 7, TouchPhase::Ended, up);
    wait(cx, 1000);
    assert_eq!(sent(&view, cx, &replies), [], "an arrow after the lift");

    // The system takes the touch away, or the keys go from under it.
    for keyboard in [false, true] {
        touch(cx, 7, TouchPhase::Started, up);
        wait(cx, 510);
        if keyboard {
            set_insets(&view, cx, 498., false);
        } else {
            touch(cx, 7, TouchPhase::Cancelled, up);
        }
        wait(cx, 1000);
        assert_eq!(sent(&view, cx, &replies), [arrow(ClientKeyCode::Up)]);
    }
}

/// Issue 2156: a finger is on the arrow key as the app leaves the screen (the
/// app switcher, a call), and its lift never arrives. The arrow stops there
/// and stays stopped after the return.
#[gpui::test]
fn issue_2156_a_held_arrow_stops_when_the_app_leaves_without_the_lift(cx: &mut TestAppContext) {
    use gpui::AppLifecyclePhase as Phase;
    let (view, cx, replies) = bare(cx, 1376.);
    let key = bounds(cx, "status-key-arrows");
    let up = point(key.center().x, key.top() + px(4.));
    let wait = |cx: &mut VisualTestContext, ms: u64| {
        cx.executor().advance_clock(Duration::from_millis(ms));
        cx.run_until_parked();
    };
    let enter = |cx: &mut VisualTestContext, phase: Phase| {
        view.update(cx, |app, cx| app.lifecycle(phase, cx));
    };
    touch(cx, 7, TouchPhase::Started, up);
    wait(cx, 510);
    enter(cx, Phase::Inactive);
    wait(cx, 3000);
    enter(cx, Phase::Active);
    wait(cx, 1000);
    assert_eq!(sent(&view, cx, &replies), [arrow(ClientKeyCode::Up)]);
    // A lift that does come late sends nothing, and a new touch works.
    touch(cx, 7, TouchPhase::Ended, up);
    cx.run_until_parked();
    assert_eq!(sent(&view, cx, &replies), [], "the late lift");
    touch(cx, 7, TouchPhase::Started, up);
    touch(cx, 7, TouchPhase::Ended, up);
    cx.run_until_parked();
    assert_eq!(sent(&view, cx, &replies), [arrow(ClientKeyCode::Up)]);
}

/// The same for a key of a hardware keyboard, which UIKit's text view repeats
/// until it hears the release: what still repeats after the app left is not
/// the person's, until the key is pressed again.
#[gpui::test]
fn issue_2156_a_hardware_key_without_its_release_stops_repeating(cx: &mut TestAppContext) {
    use gpui::{AppLifecyclePhase as Phase, KeyDownEvent, KeyUpEvent, Keystroke};
    let (view, cx, replies) = bare(cx, 1376.);
    let key = |cx: &mut VisualTestContext, is_held: bool| {
        cx.simulate_event(KeyDownEvent {
            keystroke: Keystroke::parse("down").unwrap_or_else(|e| panic!("{e}")),
            is_held,
            prefer_character_input: false,
        });
        cx.run_until_parked();
    };
    let down_key = |held: bool| match arrow(ClientKeyCode::Down) {
        ClientPaneInputEvent::Key {
            code, modifiers, ..
        } => (code, modifiers, held),
        event => panic!("{event:?}"),
    };
    let keys = |events: Vec<ClientPaneInputEvent>| {
        events
            .into_iter()
            .map(|event| match event {
                ClientPaneInputEvent::Key {
                    code,
                    modifiers,
                    kind,
                    ..
                } => (
                    code,
                    modifiers,
                    kind == sheprd_client::protocol::ClientKeyKind::Repeat,
                ),
                event => panic!("{event:?}"),
            })
            .collect::<Vec<_>>()
    };
    key(cx, false);
    key(cx, true);
    view.update(cx, |app, cx| app.lifecycle(Phase::Inactive, cx));
    for _ in 0..88 {
        key(cx, true);
    }
    view.update(cx, |app, cx| app.lifecycle(Phase::Active, cx));
    key(cx, true);
    assert_eq!(
        keys(sent(&view, cx, &replies)),
        [down_key(false), down_key(true)]
    );
    // A new press of the key is the person's, and repeats.
    key(cx, false);
    key(cx, true);
    cx.simulate_event(KeyUpEvent {
        keystroke: Keystroke::parse("down").unwrap_or_else(|e| panic!("{e}")),
    });
    assert_eq!(
        keys(sent(&view, cx, &replies)),
        [down_key(false), down_key(true)]
    );
}
