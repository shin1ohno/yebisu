//! Option + click on another row than the cursor's: Up in a shell brings an
//! old command to the line, so only a full-screen program gets Up and Down.
//! The rows of one wrapped line are walked with Left and Right.
use super::{
    arrows,
    tests::{click, editing, keys, show, write},
};
use crate::{
    app::Smoke,
    handoff_view::touch_selection_fixture::{cell, pump, ready, received},
    live::Live,
    terminal_links::{SOFT_WRAP, UNMARKED},
};
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext};
use sheprd_client::protocol::{
    ClientKeyCode, ClientShellPopupSurface, CursorState, PaneSurfaceFrame, PaneSurfacePane,
    SurfaceRect,
};
use std::{
    sync::{Arc, mpsc::Receiver},
    time::Duration,
};

fn cursor(surface: &mut PaneSurfaceFrame, x: u16, y: u16) {
    surface.frame.cursor = Some(CursorState {
        x,
        y,
        visible: true,
        shape: 1,
    });
}

/// The last cell of `row`, where the emulator marks a wrap.
fn wrap(surface: &mut PaneSurfaceFrame, row: u16) {
    let end = (usize::from(row) + 1) * usize::from(surface.frame.width) - 1;
    surface.frame.cells[end].modifier |= SOFT_WRAP;
}

#[test]
fn a_wrapped_line_is_walked_with_left_and_right() {
    let mut surface = crate::mock_peer::surface(1);
    let width = surface.frame.width;
    write(&mut surface, 0, "another line");
    write(&mut surface, 1, &"x".repeat(usize::from(width)));
    // The wide character did not fit behind these.
    write(&mut surface, 2, &"y".repeat(usize::from(width) - 1));
    write(&mut surface, 3, "日本 end");
    wrap(&mut surface, 1);
    wrap(&mut surface, 2);
    cursor(&mut surface, 6, 3);
    let one = usize::from(width);
    for (to, expected) in [
        // 日, 本, the blank and e, and one y: not the blank that fills up.
        ((width - 2, 2), Some([("up", 0), ("left", 5)])),
        ((0, 2), Some([("up", 0), ("left", 4 + one - 1)])),
        ((width - 1, 1), Some([("up", 0), ("left", 4 + one)])),
        ((3, 0), None),
        ((3, 4), None),
    ] {
        assert_eq!(arrows(&surface, to, false), expected, "{to:?}");
    }
    cursor(&mut surface, width - 3, 2);
    // Two y, 日 and 本; far behind the text there is only its end.
    let to_end = Some([("up", 0), ("right", 2 + 2 + 4)]);
    assert_eq!(
        arrows(&surface, (4, 3), false),
        Some([("up", 0), ("right", 4)])
    );
    assert_eq!(arrows(&surface, (width - 1, 3), false), to_end);
    // A frame of another width marks nothing.
    let start = 2 * usize::from(width);
    surface.frame.cells[start].modifier |= UNMARKED;
    assert_eq!(arrows(&surface, (4, 3), false), None);
    surface.frame.cells[start].modifier &= !UNMARKED;
    // Without the mark the next row is another line.
    let end = 3 * usize::from(width) - 1;
    surface.frame.cells[end].modifier &= !SOFT_WRAP;
    assert_eq!(arrows(&surface, (4, 3), false), None);
}

/// The screen of `editing`, drawn by a program on the alternate screen.
fn full_screen(surface: &mut PaneSurfaceFrame) {
    for pane in &mut surface.panes {
        pane.alternate_screen_active |= pane.focused;
    }
}

/// A popup over a full-screen program does not say what itself is.
#[test]
fn a_popup_is_not_taken_for_a_full_screen_program() {
    let mut surface = crate::mock_peer::surface(1);
    let rect = SurfaceRect {
        x: 0,
        y: 0,
        width: surface.frame.width,
        height: surface.frame.height,
    };
    surface.panes = vec![PaneSurfacePane {
        pane_id: "w1:p1".into(),
        content_revision: 1,
        rect,
        inner_rect: rect,
        scrollbar_rect: None,
        scroll: None,
        focused: true,
        mouse_reporting: false,
        sgr_pixel_mouse: false,
        alternate_screen_active: false,
        pixel_width: 0,
        pixel_height: 0,
    }];
    full_screen(&mut surface);
    let mut live = Live::default();
    live.surface = Some(Arc::new(surface.clone()));
    assert!(super::full_screen(&live));
    surface.popup = Some(Box::new(ClientShellPopupSurface {
        terminal_id: "popup-1".into(),
        title: "note".into(),
        width: None,
        height: None,
        frame: surface.frame.clone(),
        mouse_reporting: false,
        sgr_pixel_mouse: false,
        pixel_width: 0,
        pixel_height: 0,
    }));
    live.surface = Some(Arc::new(surface));
    assert!(!super::full_screen(&live));
}

#[gpui::test]
fn a_shell_gets_no_up_or_down_and_a_full_screen_program_does(cx: &mut TestAppContext) {
    let (view, cx, wire) = editing(cx, "caret-rows");
    let at = cell(&view, cx, 7, 1);
    received(&view, cx, &wire);
    click(cx, at, Modifiers::alt());
    ready(&view, cx);
    view.update(cx, |this, _| this.flush_terminal());
    assert_eq!(keys(received(&view, cx, &wire)), [], "a shell");
    show(&view, cx, full_screen);
    ready(&view, cx);
    click(cx, at, Modifiers::alt());
    ready(&view, cx);
    view.update(cx, |this, _| this.flush_terminal());
    let mut expected = vec![ClientKeyCode::Down];
    expected.extend(vec![ClientKeyCode::Right; 5]);
    assert_eq!(keys(received(&view, cx, &wire)), expected, "full screen");
}

/// What the program of a Herdr 2 terminal received after a click on `to`.
fn clicked(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    wire: &Receiver<(u32, Vec<u8>)>,
    to: (u16, u16),
) -> String {
    let at = cell(view, cx, to.0, to.1);
    let _ = wire.try_iter().count();
    click(cx, at, Modifiers::alt());
    let mut typed = Vec::new();
    for _ in 0..40 {
        view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            this.refresh_terminal_input();
            this.flush_terminal();
        });
        cx.run_until_parked();
        let chunks = wire.try_iter().filter(|(channel, _)| *channel != 0);
        typed.extend(chunks.flat_map(|(_, bytes)| bytes));
        std::thread::sleep(Duration::from_millis(5));
    }
    String::from_utf8_lossy(&typed).into_owned()
}

/// Herdr 2: the peer's output wraps the line and opens the alternate screen.
#[gpui::test]
fn herdr2_tells_a_shell_from_a_full_screen_program(cx: &mut TestAppContext) {
    on_herdr2(cx, true);
}

/// Settings › Display, Pictures: Off. Nobody says that a program is full
/// screen then, so its other rows get nothing either; the wrapped line does.
#[gpui::test]
fn herdr2_without_pictures_sends_no_up_or_down(cx: &mut TestAppContext) {
    on_herdr2(cx, false);
}

fn on_herdr2(cx: &mut TestAppContext, pictures: bool) {
    let host = crate::core_mock::Host::default();
    let (backend, wire) = host.recorded(false).unwrap_or_else(|e| panic!("peer: {e}"));
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(gpui::size(gpui::px(1200.), gpui::px(1000.)));
    view.update(cx, |this, cx| {
        this.shell.single_pane.pictures().set(pictures);
        this.select_host("caret-rows-core");
        this.connect_core_using(cx, move |_| Ok(backend));
    });
    pump(&view, cx, |this| !this.core_tabs().is_empty());
    let terminal = view.read_with(cx, |this, _| this.core_tabs()[0].panes[0].clone());
    pump(&view, cx, |this| this.terminal.input.ready);
    let shown = |view: &Entity<Smoke>, cx: &mut VisualTestContext, at: (u16, u16)| {
        pump(view, cx, |this| {
            this.handoff.stamp.is_some()
                && this.terminal.live.surface.as_ref().is_some_and(|surface| {
                    let cursor = surface.frame.cursor.as_ref();
                    cursor.is_some_and(|cursor| (cursor.x, cursor.y) == at)
                })
        });
    };
    let width = view.read_with(cx, |this, _| {
        let surface = this.terminal.live.surface.as_ref();
        surface.map_or(0, |surface| usize::from(surface.frame.width))
    });
    // An answer, then a line that needs a row and three cells.
    let line = format!(
        "\x1b[2J\x1b[1;1Han answer\r\n$ {}abc",
        "x".repeat(width - 2)
    );
    host.history().deliver_fixture(&terminal, line.as_bytes());
    shown(&view, cx, (3, 2));
    assert_eq!(clicked(&view, cx, &wire, (4, 0)), "", "another line");
    let left = "\x1b[D";
    let before = (width - 1) as u16;
    assert_eq!(
        clicked(&view, cx, &wire, (before, 1)),
        left.repeat(4),
        "the same line"
    );
    let screen = b"\x1b[?1049h\x1b[2J\x1b[1;1Hone\r\ntwo\r\nthree\x1b[3;2H";
    host.history().deliver_fixture(&terminal, screen);
    // The peer echoes the keys, so the cursor has moved by itself.
    shown(&view, cx, (1, 2));
    let keys = if pictures { "\x1b[A\x1b[A\x1b[D" } else { "" };
    assert_eq!(clicked(&view, cx, &wire, (0, 0)), keys, "full screen");
    // The program ended: the shell's screen is back.
    let ended = b"\x1b[?1049l\x1b[2J\x1b[1;1Hold\r\n$ ";
    host.history().deliver_fixture(&terminal, ended);
    shown(&view, cx, (2, 1));
    assert_eq!(clicked(&view, cx, &wire, (0, 0)), "", "the shell again");
}
