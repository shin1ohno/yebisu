//! The status bar's keys for a finger while the software keyboard is down,
//! with raw touches through GPUI's recognizer, to what the peer receives.
use super::{
    bar_tests::down,
    tests::{float_keyboard, install, never_zoom, press_row_key, set_insets, wait_for_terminal},
    *,
};
use crate::{handoff_view::touch_selection_fixture::touch, mock_peer};
use gpui::{Entity, Pixels, Point, TestAppContext, TouchPhase, VisualTestContext, size};
use sheprd_client::protocol::{ClientKeyCode, ClientMessage, ClientPaneInputEvent};
use std::{
    sync::mpsc::Receiver,
    time::{Duration, Instant},
};

pub(in crate::shell) type Replies = Receiver<ClientMessage>;

/// A connected terminal in a window `width` wide, without any keyboard.
pub(in crate::shell) fn bare(
    cx: &mut TestAppContext,
    width: f32,
) -> (Entity<Smoke>, &mut VisualTestContext, Replies) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1376.), px(1032.)));
    let (client, replies) =
        mock_peer::connect_recorded(1).unwrap_or_else(|error| panic!("{error}"));
    view.update(cx, |app, _| install(app, client));
    wait_for_terminal(&view, cx);
    never_zoom(&view, cx);
    cx.simulate_resize(size(px(width), px(1032.)));
    cx.run_until_parked();
    set_insets(&view, cx, 0., false);
    wait_for_terminal(&view, cx);
    (view, cx, replies)
}

pub(in crate::shell) fn bounds(
    cx: &mut VisualTestContext,
    id: &'static str,
) -> gpui::Bounds<Pixels> {
    cx.debug_bounds(id).unwrap_or_else(|| panic!("no {id}"))
}

pub(in crate::shell) fn tap(cx: &mut VisualTestContext, at: Point<Pixels>) {
    touch(cx, 7, TouchPhase::Started, at);
    touch(cx, 7, TouchPhase::Ended, at);
    cx.run_until_parked();
}

/// The next pane input that arrives. Input that found the connection's queue
/// full waits for the app's next poll, which nothing else runs here.
pub(in crate::shell) fn arrived(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    replies: &Replies,
) -> ClientPaneInputEvent {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        view.update(cx, |app, cx| app.poll_terminal(cx));
        match replies.recv_timeout(Duration::from_millis(20)) {
            Ok(ClientMessage::ClientShellPaneInput { events, .. }) => {
                assert_eq!(events.len(), 1, "{events:?}");
                return events
                    .into_iter()
                    .next()
                    .unwrap_or_else(|| panic!("empty input"));
            }
            Ok(_) => {}
            Err(error) => assert!(Instant::now() < deadline, "no pane input: {error}"),
        }
    }
}

/// Every pane input that has arrived when `esc` arrives after it. Input waits
/// for a frame of a new size, so that comes first.
pub(in crate::shell) fn sent(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    replies: &Replies,
) -> Vec<ClientPaneInputEvent> {
    wait_for_terminal(view, cx);
    press_row_key(view, cx, "esc");
    let mut events = Vec::new();
    loop {
        let event = arrived(view, cx, replies);
        if event == down(ClientKeyCode::Esc, 0) {
            return events;
        }
        events.push(event);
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
        assert_eq!(
            arrived(&view, cx, &replies),
            down(ClientKeyCode::Enter, 0),
            "{width}"
        );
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
        let (view, cx, replies) = bare(cx, width);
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
            assert_eq!(arrived(&view, cx, &replies), arrow(code), "{width} {id}");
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
        assert_eq!(arrived(&view, cx, &replies), down(code, 0), "{id}");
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
    let (client, _replies) = crate::find::peer::connect().unwrap_or_else(|error| panic!("{error}"));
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

/// A trackpad's click has no swipe: it presses the arrow under it, once.
#[gpui::test]
fn a_click_presses_the_arrow_under_the_pointer(cx: &mut TestAppContext) {
    let (view, cx, replies) = bare(cx, 1376.);
    for (id, code) in [
        ("status-key-up", ClientKeyCode::Up),
        ("status-key-down", ClientKeyCode::Down),
        ("status-key-left", ClientKeyCode::Left),
        ("status-key-right", ClientKeyCode::Right),
        ("status-key-enter", ClientKeyCode::Enter),
    ] {
        let at = bounds(cx, id).center();
        cx.simulate_click(at, Modifiers::default());
        cx.run_until_parked();
        assert_eq!(sent(&view, cx, &replies), [down(code, 0)], "{id}");
    }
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

/// The keys move under a held finger, as when the window gets narrower or
/// another item comes into the status bar. The lift still ends the repeats.
#[gpui::test]
fn a_held_arrow_ends_with_the_lift_after_the_key_moved(cx: &mut TestAppContext) {
    let (view, cx, replies) = bare(cx, 1376.);
    let key = bounds(cx, "status-key-arrows");
    let up = point(key.center().x, key.top() + px(4.));
    let wait = |cx: &mut VisualTestContext, ms: u64| {
        cx.executor().advance_clock(Duration::from_millis(ms));
        cx.run_until_parked();
    };
    for lift in [TouchPhase::Ended, TouchPhase::Cancelled] {
        touch(cx, 7, TouchPhase::Started, up);
        wait(cx, 510);
        cx.simulate_resize(size(px(1100.), px(1032.)));
        cx.run_until_parked();
        assert!(
            !bounds(cx, "status-key-arrows").contains(&up),
            "fixture: the key did not move"
        );
        // It is the same finger on the same arrow.
        touch(cx, 7, TouchPhase::Moved, up + point(px(1.), px(0.)));
        wait(cx, 100);
        touch(cx, 7, lift, up);
        let held = sent(&view, cx, &replies);
        assert!(held.len() >= 2, "{lift:?}: {held:?}");
        assert!(held.iter().all(|key| *key == arrow(ClientKeyCode::Up)));
        wait(cx, 1000);
        assert_eq!(sent(&view, cx, &replies), [], "{lift:?}");
        cx.simulate_resize(size(px(1376.), px(1032.)));
        cx.run_until_parked();
    }
}

/// A finger that waits on the arrow key while another terminal comes under
/// it: neither the hold nor the lift may press a key there.
#[gpui::test]
fn a_held_arrow_never_reaches_another_terminal(cx: &mut TestAppContext) {
    let (view, cx, replies) = bare(cx, 1376.);
    let key = bounds(cx, "status-key-arrows");
    let up = point(key.center().x, key.top() + px(4.));
    let wait = |cx: &mut VisualTestContext, ms: u64| {
        cx.executor().advance_clock(Duration::from_millis(ms));
        cx.run_until_parked();
    };
    for held in [100, 510] {
        touch(cx, 7, TouchPhase::Started, up);
        wait(cx, held);
        let before = usize::from(held > 500);
        view.update(cx, |app, cx| {
            let mut live = app
                .terminal
                .link
                .inbox
                .lock()
                .unwrap_or_else(|error| panic!("{error}"));
            live.input_epoch += 1;
            drop(live);
            app.poll_terminal(cx);
        });
        wait(cx, 1000);
        touch(cx, 7, TouchPhase::Ended, up);
        wait(cx, 1000);
        assert_eq!(
            sent(&view, cx, &replies).len(),
            before,
            "held for {held} ms"
        );
        // The next touch is for the terminal that is there now.
        tap(cx, up);
        assert_eq!(sent(&view, cx, &replies), [arrow(ClientKeyCode::Up)]);
    }
}

/// The key goes and comes back under a resting finger, as when the
/// connection drops for a moment. That finger pressed nothing on it.
#[gpui::test]
fn a_finger_from_before_the_key_came_back_presses_nothing(cx: &mut TestAppContext) {
    let (view, cx, replies) = bare(cx, 1376.);
    let key = bounds(cx, "status-key-arrows");
    let up = point(key.center().x, key.top() + px(4.));
    touch(cx, 7, TouchPhase::Started, up);
    for keyboard in [498., 0.] {
        set_insets(&view, cx, keyboard, false);
    }
    assert!(cx.debug_bounds("status-key-arrows").is_some(), "fixture");
    touch(cx, 7, TouchPhase::Moved, up + point(px(1.), px(0.)));
    cx.executor().advance_clock(Duration::from_millis(1000));
    cx.run_until_parked();
    touch(cx, 7, TouchPhase::Ended, up);
    cx.run_until_parked();
    assert_eq!(sent(&view, cx, &replies), []);
}

/// Herdr 2 gets the bytes of the same touches.
#[gpui::test]
fn issue_1168_enter_answers_on_herdr_2_too(cx: &mut TestAppContext) {
    use crate::palette::tests::support::{Wire, connected};
    let (view, cx, wire) = connected(cx, true);
    set_insets(&view, cx, 0., false);
    wait_for_terminal(&view, cx);
    for id in ["status-key-up", "status-key-tab", "status-key-enter"] {
        let at = bounds(cx, id).center();
        tap(cx, at);
    }
    let Wire::Core(wire) = wire else {
        panic!("not a Herdr 2 peer");
    };
    let expected = "\u{1b}[A\t\r";
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut bytes = Vec::new();
    while bytes.len() < expected.len() && Instant::now() < deadline {
        view.update(cx, |app, cx| app.poll_terminal(cx));
        cx.run_until_parked();
        for (_, sent) in wire.try_iter() {
            bytes.extend(sent);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(String::from_utf8_lossy(&bytes), expected);
}

/// A compact window has Escape and Tab only on its key row, so they must
/// work there too while the terminal has no focus.
#[gpui::test]
fn the_compact_rows_keys_need_no_focus_without_a_keyboard(cx: &mut TestAppContext) {
    let (view, cx, replies) = bare(cx, 340.);
    let focused = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        cx.update(|window, app| view.read(app).terminal_focus.is_focused(window))
    };
    cx.update(|window, app| view.update(app, |app, cx| app.focus.focus(window, cx)));
    cx.run_until_parked();
    assert!(!focused(&view, cx), "fixture");
    let press = |cx: &mut VisualTestContext, id: &'static str| {
        let at = bounds(cx, id).center();
        tap(cx, at);
        assert!(!focused(&view, cx), "{id} raised the keyboard");
    };
    for (id, code) in [
        ("key-band-esc", ClientKeyCode::Esc),
        ("key-band-tab", ClientKeyCode::Tab),
        ("status-key-enter", ClientKeyCode::Enter),
    ] {
        press(cx, id);
        assert_eq!(arrived(&view, cx, &replies), down(code, 0), "{id}");
    }
    press(cx, "key-band-ctrl");
    press(cx, "key-band-esc");
    assert_eq!(arrived(&view, cx, &replies), down(ClientKeyCode::Esc, 2));
}

/// Taps the compact row's key with the element `id`, which is put first there.
fn tap_row_key(view: &Entity<Smoke>, cx: &mut VisualTestContext, id: &'static str) {
    use yebisu_parity::key_rows::{Edit, Entry, KeyRows, Surface, Zone, catalog};
    let mut rows = KeyRows::default();
    let name = id.trim_start_matches("key-band-");
    let entry = Entry::Builtin(catalog::id_of(name).unwrap_or_else(|| panic!("no {name}")));
    let edit = Edit::Move {
        surface: Surface::Compact,
        entry,
        zone: Zone::Keys,
        index: 0,
    };
    rows.apply(edit).unwrap_or_else(|error| panic!("{error}"));
    view.update(cx, |app, cx| {
        app.shell.frame.key_rows = rows.into();
        cx.notify();
    });
    cx.run_until_parked();
    let at = bounds(cx, id).center();
    tap(cx, at);
}

/// The Herdr prefix is a key as the others of the compact row: without a
/// keyboard it needs no focus either, and the key after it belongs to it.
#[gpui::test]
fn the_compact_rows_prefix_key_needs_no_focus_without_a_keyboard(cx: &mut TestAppContext) {
    let config = "[keys]\nprefix = 'ctrl+a'\nnew_tab = 'prefix+tab'\n";
    let (view, cx, replies) = bare(cx, 340.);
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let herdr_style = |cx: &mut VisualTestContext, on: bool| {
        view.update_in(cx, |app, window, cx| {
            app.actions.herdr_prefix = on;
            app.actions.host_keys.set_test_config(&app.terminal, config);
            app.focus.focus(window, cx);
        });
        cx.run_until_parked();
    };
    let focused = |cx: &mut VisualTestContext| {
        cx.update(|window, app| view.read(app).terminal_focus.is_focused(window))
    };
    // With the iPad's own shortcuts it is the host's prefix, sent as it is.
    herdr_style(cx, false);
    assert!(!focused(cx), "fixture");
    tap_row_key(&view, cx, "key-band-prefix");
    assert_eq!(
        arrived(&view, cx, &replies),
        down(ClientKeyCode::Char('a'), 2)
    );
    // With Herdr's it waits for its second key, and says so.
    herdr_style(cx, true);
    tap_row_key(&view, cx, "key-band-prefix");
    assert!(cx.debug_bounds("prefix-pending").is_some(), "not armed");
    tap_row_key(&view, cx, "key-band-tab");
    assert!(cx.debug_bounds("prefix-pending").is_none(), "still armed");
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        view.update(cx, |app, cx| app.poll_terminal(cx));
        match replies.recv_timeout(Duration::from_millis(20)) {
            Ok(ClientMessage::ClientShellEndpointRequest { request, .. }) => {
                assert!(request.contains("tab.create"), "{request}");
                break;
            }
            Ok(ClientMessage::ClientShellPaneInput { events, .. }) => {
                panic!("the terminal got {events:?}")
            }
            _ => assert!(Instant::now() < deadline, "no new tab"),
        }
    }
    assert!(!focused(cx), "the prefix raised the keyboard");
}

/// Only the prefix that was pressed without the focus waits without it: a
/// later one of a focused terminal ends when the focus goes.
#[gpui::test]
fn a_later_prefix_of_a_focused_terminal_ends_with_the_focus(cx: &mut TestAppContext) {
    let (view, cx, _replies) = bare(cx, 340.);
    let focus = |cx: &mut VisualTestContext, terminal: bool| {
        view.update_in(cx, |app, window, cx| {
            app.actions.herdr_prefix = true;
            let config = "[keys]\nprefix = 'ctrl+a'\n";
            app.actions.host_keys.set_test_config(&app.terminal, config);
            let focus = if terminal {
                app.terminal_focus.clone()
            } else {
                app.focus.clone()
            };
            focus.focus(window, cx);
        });
        cx.run_until_parked();
    };
    let armed =
        |cx: &mut VisualTestContext| view.read_with(cx, |app, _| app.actions.host_keys.armed());
    focus(cx, false);
    tap_row_key(&view, cx, "key-band-prefix");
    assert!(armed(cx), "fixture");
    tap_row_key(&view, cx, "key-band-esc");
    assert!(!armed(cx), "Escape gives it up");
    focus(cx, true);
    cx.simulate_keystrokes("ctrl-a");
    cx.run_until_parked();
    assert!(armed(cx), "fixture: a hardware key");
    focus(cx, false);
    assert!(!armed(cx));
}

/// A sheet over the terminal ends a prefix that was pressed without the
/// focus, as it does one that a focused terminal waits with.
#[gpui::test]
fn a_prefix_without_focus_ends_when_a_sheet_opens(cx: &mut TestAppContext) {
    type Step = fn(&mut Smoke, &mut Window, &mut Context<Smoke>);
    let sheets: [(&str, Step); 3] = [
        ("Settings", Smoke::begin_settings_modal),
        ("Compose", Smoke::open_compose),
        ("forwards", |app, window, cx| {
            app.setup.hosts = vec!["sandbox".into()];
            app.open_forward_sheet("sandbox".into(), window, cx);
        }),
    ];
    for (name, open) in sheets {
        let (view, cx, _replies) = bare(cx, 340.);
        view.update_in(cx, |app, window, cx| {
            app.actions.herdr_prefix = true;
            app.focus.focus(window, cx);
        });
        cx.run_until_parked();
        tap_row_key(&view, cx, "key-band-prefix");
        let armed =
            |cx: &mut VisualTestContext| view.read_with(cx, |app, _| app.actions.host_keys.armed());
        assert!(armed(cx), "fixture");
        view.update_in(cx, |app, window, cx| {
            open(app, window, cx);
            assert!(app.input_modal(), "{name} did not open");
            cx.notify();
        });
        cx.run_until_parked();
        assert!(!armed(cx), "{name}");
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
