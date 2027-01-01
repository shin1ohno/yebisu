//! Option + click through GPUI's mouse dispatch, with the keys the program
//! received (#465).
use super::arrows;
use crate::{
    app::Smoke,
    handoff_view::touch_selection_fixture::{
        PANE, Wire, cell, connected, pump, range, ready, received,
    },
    terminal_input::GeneratedInput,
};
use gpui::{
    Entity, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point, TestAppContext,
    VisualTestContext,
};
use sheprd_client::protocol::{
    ClientKeyCode, ClientKeyKind, ClientPaneInputEvent, ClientShellPopupSurface, CursorState,
    PaneSurfaceFrame,
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// Writes `text` on `row`, a wide character with an empty second cell.
pub(super) fn write(surface: &mut PaneSurfaceFrame, row: u16, text: &str) {
    let width = usize::from(surface.frame.width);
    let start = usize::from(row) * width;
    let cells = &mut surface.frame.cells[start..start + width];
    for cell in cells.iter_mut() {
        cell.symbol = " ".into();
    }
    let mut at = 0;
    for ch in text.chars() {
        cells[at].symbol = ch.to_string();
        at += 1;
        if unicode_width::UnicodeWidthChar::width(ch) == Some(2) {
            cells[at].symbol.clear();
            at += 1;
        }
    }
}

fn edited(surface: &mut PaneSurfaceFrame) {
    write(surface, 0, "ab日本cd");
    write(surface, 1, "second line");
    write(surface, 2, "");
    surface.frame.cursor = Some(CursorState {
        x: 2,
        y: 0,
        visible: true,
        shape: 1,
    });
}

#[test]
fn issue_465_a_wide_character_is_one_press_and_the_end_is_the_texts() {
    let mut surface = crate::mock_peer::surface(1);
    edited(&mut surface);
    for (to, expected) in [
        ((8, 0), [("down", 0), ("right", 4)]),
        ((60, 0), [("down", 0), ("right", 4)]),
        ((4, 0), [("down", 0), ("right", 1)]),
        ((5, 0), [("down", 0), ("right", 1)]),
        ((0, 0), [("down", 0), ("left", 2)]),
        ((2, 0), [("down", 0), ("right", 0)]),
        ((7, 1), [("down", 1), ("right", 5)]),
        ((70, 1), [("down", 1), ("right", 9)]),
        // The program's own caret stops at the end of a shorter row.
        ((30, 2), [("down", 2), ("right", 0)]),
    ] {
        assert_eq!(arrows(&surface, to, true), Some(expected), "{to:?}");
    }
    if let Some(cursor) = &mut surface.frame.cursor {
        (cursor.x, cursor.y) = (8, 1);
    }
    assert_eq!(
        arrows(&surface, (6, 0), true),
        Some([("up", 1), ("left", 2)])
    );
    if let Some(cursor) = &mut surface.frame.cursor {
        (cursor.x, cursor.y) = (11, 1);
    }
    // Up leaves it behind d, column 8: five characters to b, not eight.
    assert_eq!(
        arrows(&surface, (1, 0), true),
        Some([("up", 1), ("left", 5)])
    );
    // Only a full-screen program has rows that Up and Down go to.
    for to in [(6, 0), (3, 2)] {
        assert_eq!(arrows(&surface, to, false), None, "{to:?}");
    }
    // A program that hides the cursor draws its own somewhere else.
    if let Some(cursor) = &mut surface.frame.cursor {
        cursor.visible = false;
    }
    assert_eq!(arrows(&surface, (6, 0), true), None);
}

pub(super) fn click(cx: &mut VisualTestContext, at: Point<Pixels>, modifiers: Modifiers) {
    cx.simulate_mouse_move(at, None, modifiers);
    cx.simulate_mouse_down(at, MouseButton::Left, modifiers);
    cx.simulate_mouse_up(at, MouseButton::Left, modifiers);
}

pub(super) fn editing<'a>(
    cx: &'a mut TestAppContext,
    host: &str,
) -> (Entity<Smoke>, &'a mut VisualTestContext, Wire) {
    showing(cx, host, edited)
}

fn showing<'a>(
    cx: &'a mut TestAppContext,
    host: &str,
    edited: fn(&mut PaneSurfaceFrame),
) -> (Entity<Smoke>, &'a mut VisualTestContext, Wire) {
    let (view, cx, wire) = connected(cx, host);
    view.update(cx, |this, cx| {
        let shown = this.terminal.live.surface.as_ref();
        let mut surface = shown.map_or_else(|| panic!("surface"), |shown| (**shown).clone());
        edited(&mut surface);
        let surface = Arc::new(surface);
        this.terminal.live.surface = Some(surface.clone());
        let mut live = this
            .terminal
            .link
            .inbox
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        live.surface = Some(surface);
        cx.notify();
    });
    ready(&view, cx);
    (view, cx, wire)
}

/// The keys pressed, and nothing else received.
pub(super) fn keys(events: Vec<ClientPaneInputEvent>) -> Vec<ClientKeyCode> {
    events
        .into_iter()
        .filter_map(|event| match event {
            ClientPaneInputEvent::Key {
                code,
                modifiers: 0,
                kind: ClientKeyKind::Press,
                repeat_count: 1,
                ..
            } => Some(code),
            ClientPaneInputEvent::Key {
                kind: ClientKeyKind::Release,
                ..
            } => None,
            other => panic!("not an arrow: {other:?}"),
        })
        .collect()
}

#[gpui::test]
fn issue_465_option_click_sends_the_arrows_to_the_cell(cx: &mut TestAppContext) {
    // Whether a plain press starts a selection or only a double one does.
    for (host, drag_select) in [("caret-drag", true), ("caret-double", false)] {
        let (view, cx, wire) = editing(cx, host);
        view.update(cx, |this, _| this.handoff.drag_select = drag_select);
        let at = cell(&view, cx, 8, 0);
        received(&view, cx, &wire);
        click(cx, at, Modifiers::alt());
        ready(&view, cx);
        assert_eq!(range(&view, cx), None, "a selection is left");
        view.update(cx, |this, _| this.flush_terminal());
        assert_eq!(
            keys(received(&view, cx, &wire)),
            vec![ClientKeyCode::Right; 4],
            "{host}"
        );
        // Up would have put an old command there: no Resume may follow it (#288).
        let begun = view.read_with(cx, |this, _| this.shell.resume_offer.has_begun(PANE));
        assert!(begun, "{host}: the line counts as empty");
    }
}

/// A plain click, another chord and an Option + drag send no key.
#[gpui::test]
fn issue_465_no_other_press_moves_the_caret(cx: &mut TestAppContext) {
    let (view, cx, wire) = editing(cx, "caret-other");
    let (at, far) = (cell(&view, cx, 8, 0), cell(&view, cx, 6, 1));
    received(&view, cx, &wire);
    click(cx, at, Modifiers::none());
    ready(&view, cx);
    click(cx, far, Modifiers::alt() | Modifiers::shift());
    ready(&view, cx);
    view.update(cx, |this, _| this.flush_terminal());
    assert_eq!(keys(received(&view, cx, &wire)), []);

    let (at, far) = (cell(&view, cx, 8, 9), cell(&view, cx, 6, 12));
    cx.simulate_mouse_move(at, None, Modifiers::alt());
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::alt());
    cx.simulate_mouse_move(far, Some(MouseButton::Left), Modifiers::alt());
    cx.simulate_mouse_up(far, MouseButton::Left, Modifiers::alt());
    assert!(
        range(&view, cx).is_some_and(|(from, to, _)| from != to),
        "an Option + drag selects"
    );
    ready(&view, cx);
    assert_eq!(keys(received(&view, cx, &wire)), []);
}

/// A drag that comes back to its cell was still a drag, and leaves nothing
/// Copy would take.
#[gpui::test]
fn issue_465_a_drag_out_and_back_moves_no_caret(cx: &mut TestAppContext) {
    for (host, drag_select) in [("caret-back", true), ("caret-back-double", false)] {
        // Below the edit bar, which takes the pointer over the first rows.
        let (view, cx, wire) = showing(cx, host, |surface| {
            write(surface, 9, "ab日本cd");
            if let Some(cursor) = &mut surface.frame.cursor {
                (cursor.x, cursor.y, cursor.visible) = (2, 9, true);
            }
        });
        view.update(cx, |this, _| {
            this.handoff.drag_select = drag_select;
            this.handoff.copy_on_select = true;
        });
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("before".into()));
        let (at, far) = (cell(&view, cx, 8, 9), cell(&view, cx, 6, 12));
        received(&view, cx, &wire);
        cx.simulate_mouse_move(at, None, Modifiers::alt());
        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::alt());
        cx.simulate_mouse_move(far, Some(MouseButton::Left), Modifiers::alt());
        cx.simulate_mouse_move(at, Some(MouseButton::Left), Modifiers::alt());
        cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::alt());
        ready(&view, cx);
        view.update(cx, |this, cx| {
            this.flush_terminal();
            assert!(!this.is_selecting(), "{host}: typing is paused");
            this.copy_selection(cx);
        });
        assert_eq!(keys(received(&view, cx, &wire)), [], "{host}");
        let text = cx.read_from_clipboard().and_then(|item| item.text());
        assert_eq!(text.as_deref(), Some("before"), "{host}");
        // The next click is one again.
        click(cx, at, Modifiers::alt());
        ready(&view, cx);
        view.update(cx, |this, _| this.flush_terminal());
        assert_eq!(keys(received(&view, cx, &wire)).len(), 4, "{host}");
    }
}

/// Herdr 2: the peer's own output puts the cursor, and bytes arrive.
#[gpui::test]
fn issue_465_option_click_sends_the_arrows_on_herdr2(cx: &mut TestAppContext) {
    let host = crate::core_mock::Host::default();
    let (backend, wire) = host.recorded(false).unwrap_or_else(|e| panic!("peer: {e}"));
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(gpui::size(gpui::px(1200.), gpui::px(1000.)));
    view.update(cx, |this, cx| {
        this.select_host("caret-core");
        this.connect_core_using(cx, move |_| Ok(backend));
    });
    pump(&view, cx, |this| !this.core_tabs().is_empty());
    let terminal = view.read_with(cx, |this, _| this.core_tabs()[0].panes[0].clone());
    let line = "\x1b[2J\x1b[1;1Hab日本cd\x1b[1;3H";
    pump(&view, cx, |this| this.terminal.input.ready);
    host.history().deliver_fixture(&terminal, line.as_bytes());
    pump(&view, cx, |this| {
        this.terminal.live.surface.as_ref().is_some_and(|surface| {
            surface.frame.cells[2].symbol == "日"
                && surface.frame.cursor.as_ref().is_some_and(|c| c.x == 2)
        }) && this.handoff.stamp.is_some()
    });
    let at = cell(&view, cx, 8, 0);
    let _ = wire.try_iter().count();
    click(cx, at, Modifiers::alt());
    let mut typed = Vec::new();
    for _ in 0..60 {
        view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            this.refresh_terminal_input();
            this.flush_terminal();
        });
        cx.run_until_parked();
        typed.extend(
            wire.try_iter()
                .filter(|(channel, _)| *channel != 0)
                .flat_map(|(_, bytes)| bytes),
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(String::from_utf8_lossy(&typed), "\x1b[C".repeat(4));
}

/// A popup terminal has the keys while it shows: its cursor and its text
/// count, not the pane's under it.
#[test]
fn issue_465_a_click_in_a_popup_moves_the_popups_caret() {
    let mut surface = crate::mock_peer::surface(1);
    edited(&mut surface);
    let mut frame = surface.frame.clone();
    (frame.width, frame.height) = (20, 2);
    frame.cells.truncate(40);
    for (at, cell) in frame.cells.iter_mut().enumerate() {
        let text = "a note in a popup";
        cell.symbol = text.get(at..at + 1).unwrap_or(" ").into();
    }
    frame.cursor = Some(CursorState {
        x: 9,
        y: 0,
        visible: true,
        shape: 1,
    });
    surface.popup = Some(Box::new(ClientShellPopupSurface {
        terminal_id: "popup-1".into(),
        title: "note".into(),
        width: None,
        height: None,
        frame,
        mouse_reporting: false,
        sgr_pixel_mouse: false,
        pixel_width: 0,
        pixel_height: 0,
    }));
    for (to, expected) in [
        ((3, 0), Some([("down", 0), ("left", 6)])),
        ((19, 0), Some([("down", 0), ("right", 8)])),
        // Outside the popup.
        ((8, 5), None),
    ] {
        assert_eq!(arrows(&surface, to, false), expected, "{to:?}");
    }
}

/// The second click of a double one selects, as without Option: before the
/// program has answered the first, it would move the caret twice.
#[gpui::test]
fn issue_465_a_double_click_moves_the_caret_once(cx: &mut TestAppContext) {
    let (view, cx, wire) = editing(cx, "caret-twice");
    let at = cell(&view, cx, 8, 0);
    received(&view, cx, &wire);
    for click_count in [1, 2] {
        cx.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::alt(),
            click_count,
            first_mouse: false,
        });
        cx.simulate_event(MouseUpEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::alt(),
            click_count,
        });
        ready(&view, cx);
        view.update(cx, |this, _| this.flush_terminal());
    }
    assert_eq!(
        keys(received(&view, cx, &wire)),
        vec![ClientKeyCode::Right; 4]
    );
}

/// Eighty columns of text, more presses than the line of typed keys holds.
fn long_line(surface: &mut PaneSurfaceFrame) {
    write(
        surface,
        0,
        &"x".repeat(usize::from(surface.frame.width) - 1),
    );
}

pub(super) fn show(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    edit: fn(&mut PaneSurfaceFrame),
) {
    view.update(cx, |this, _| {
        let shown = this.terminal.live.surface.as_ref();
        let mut surface = shown.map_or_else(|| panic!("surface"), |shown| (**shown).clone());
        edit(&mut surface);
        let surface = Arc::new(surface);
        this.terminal.live.surface = Some(surface.clone());
        let live = this.terminal.link.inbox.lock();
        live.unwrap_or_else(|e| e.into_inner()).surface = Some(surface);
    });
}

/// While the terminal waits for a frame of its new size the keys wait in
/// line: all of a move, never its first part.
#[gpui::test]
fn issue_465_a_long_move_during_a_resize_is_sent_whole(cx: &mut TestAppContext) {
    for report_all in [false, true] {
        let (view, cx, wire) = editing(cx, "caret-resize");
        show(&view, cx, long_line);
        ready(&view, cx);
        view.update(cx, |this, _| {
            let live = this.terminal.link.inbox.lock();
            live.unwrap_or_else(|e| e.into_inner()).keyboard_report_all = report_all;
        });
        ready(&view, cx);
        let at = cell(&view, cx, 78, 0);
        received(&view, cx, &wire);
        cx.simulate_mouse_move(at, None, Modifiers::alt());
        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::alt());
        view.update(cx, |this, _| {
            let mut size = sheprd_client::ConnectOptions::default();
            size.surface_size.cols = 81;
            size.surface_size.rows = 24;
            this.terminal.size = Some(size);
            this.refresh_terminal_input();
            assert!(!this.terminal.input.ready, "nothing is pending");
        });
        cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::alt());
        ready(&view, cx);
        // The connection's own queue is shorter than the move: polls go on.
        let until = Instant::now() + Duration::from_secs(10);
        while !view.update(cx, |this, _| {
            this.terminal.size = None;
            this.refresh_terminal_input();
            this.flush_terminal();
            let status = &this.terminal.live.status;
            assert!(!status.contains("refused"), "{status}");
            this.terminal.input.flushed()
        }) {
            assert!(Instant::now() < until, "the move never left");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            keys(received(&view, cx, &wire)).len(),
            76,
            "report all {report_all}"
        );
    }
}

/// Neither past a paste that is still on its way nor into a selection.
#[gpui::test]
fn issue_465_a_click_overtakes_no_paste_and_no_selection(cx: &mut TestAppContext) {
    let (view, cx, wire) = editing(cx, "caret-paused");
    type Pause = fn(&mut Smoke, bool);
    let pauses: [Pause; 2] = [
        |this, on| this.handoff.preparing = on,
        |this, on| this.handoff.select_mode = on,
    ];
    for pause in pauses {
        let at = cell(&view, cx, 8, 0);
        received(&view, cx, &wire);
        cx.simulate_mouse_move(at, None, Modifiers::alt());
        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::alt());
        view.update(cx, |this, _| pause(this, true));
        cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::alt());
        view.update(cx, |this, _| pause(this, false));
        ready(&view, cx);
        view.update(cx, |this, _| this.flush_terminal());
        assert_eq!(keys(received(&view, cx, &wire)), []);
    }
}

/// Text typed before the click still waits: it will move the cursor, so the
/// count from the drawn one would be wrong.
#[gpui::test]
fn issue_465_a_click_behind_waiting_text_sends_nothing(cx: &mut TestAppContext) {
    let (view, cx, wire) = editing(cx, "caret-behind");
    let at = cell(&view, cx, 8, 0);
    received(&view, cx, &wire);
    cx.simulate_mouse_move(at, None, Modifiers::alt());
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::alt());
    view.update(cx, |this, _| {
        this.refresh_terminal_input();
        let Some(destination) = this.terminal.input.destination.clone() else {
            panic!("no destination");
        };
        // A commit that was on its way when the press landed.
        assert!(this.terminal.input.queue(GeneratedInput {
            destination,
            event: ClientPaneInputEvent::TextCommit("w".into()),
        }));
    });
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::alt());
    ready(&view, cx);
    view.update(cx, |this, _| this.flush_terminal());
    assert_eq!(
        received(&view, cx, &wire),
        [ClientPaneInputEvent::TextCommit("w".into())]
    );
}

/// Another pane took the keys between the press and the release: the click
/// was not meant for it.
#[gpui::test]
fn issue_465_a_click_stays_with_the_place_it_was_pressed_in(cx: &mut TestAppContext) {
    let (view, cx, wire) = editing(cx, "caret-place");
    let at = cell(&view, cx, 8, 0);
    received(&view, cx, &wire);
    cx.simulate_mouse_move(at, None, Modifiers::alt());
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::alt());
    view.update(cx, |this, _| {
        // As `Live::apply` counts a change of destination, and a poll sees it.
        this.terminal.live.input_epoch += 1;
        let live = this.terminal.link.inbox.lock();
        live.unwrap_or_else(|e| e.into_inner()).input_epoch += 1;
    });
    view.read_with(cx, |t, _| {
        eprintln!(
            "DBG A {:?} {:?} {:?}",
            t.terminal.caret_press.0, t.handoff.stamp, t.terminal.input.ready
        )
    });
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::alt());
    view.read_with(cx, |t, _| {
        eprintln!(
            "DBG B {:?} {:?} {:?} {}",
            t.terminal.input.destination,
            t.handoff.stamp,
            t.terminal.input.ready,
            t.terminal.live.status
        )
    });
    ready(&view, cx);
    view.update(cx, |this, _| this.flush_terminal());
    assert_eq!(keys(received(&view, cx, &wire)), []);
}
