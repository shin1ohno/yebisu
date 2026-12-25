//! Issue 171: one cell width for painting, taps, the caret and the PTY size.
use super::*;
use crate::settings::{SettingsHost, font::Key};
use gpui::EntityInputHandler as _;
use sheprd_client::protocol::CursorState;

fn columns(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> u16 {
    view.read_with(cx, |this, _| {
        this.terminal.size.map_or(0, |size| size.surface_size.cols)
    })
}

/// Waits for the frame the computer drew at the last size, with the cursor in `column`.
fn settle(view: &Entity<Smoke>, cx: &mut VisualTestContext, column: u16) {
    let cols = columns(view, cx);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !view.update(cx, |this, cx| {
        this.poll_terminal(cx);
        let surface = this.terminal.live.surface.as_deref();
        surface.is_some_and(|surface| surface.frame.width == cols)
    }) {
        assert!(Instant::now() < deadline, "no frame of {cols} columns");
        std::thread::sleep(Duration::from_millis(5));
    }
    view.update(cx, |this, cx| {
        let surface = this.terminal.live.surface.as_mut();
        let surface = Arc::make_mut(surface.unwrap_or_else(|| panic!("no frame")));
        surface.frame.cursor = Some(CursorState {
            x: column,
            y: 1,
            visible: true,
            shape: 0,
        });
        cx.notify();
    });
    cx.run_until_parked();
}

fn caret(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Bounds<Pixels> {
    cx.update(|window, app| {
        view.update(app, |this, cx| {
            this.terminal_focus.focus(window, cx);
            this.bounds_for_range(0..0, Bounds::default(), window, cx)
                .unwrap_or_else(|| panic!("no caret rectangle"))
        })
    })
}

#[gpui::test]
fn issue_171_narrower_cells_give_more_columns_and_taps_and_caret_follow(cx: &mut TestAppContext) {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../../target/cell-width-{}", std::process::id()));
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1000.), px(800.)));
    let (client, receipts) =
        mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("private peer: {e}"));
    install(&view, cx, client);
    let host = SettingsHost::open(root.clone()).unwrap_or_else(|e| panic!("{e}"));
    view.update(cx, |this, cx| {
        this.settings = Some(host);
        cx.notify();
    });
    cx.run_until_parked();
    let natural = view.read_with(cx, |this, _| this.terminal.geometry.cell_width);
    let before = columns(&view, cx);
    assert!(natural > 0. && before > 0);

    // No restart and no new connection: the next frame has the new width.
    view.update(cx, |this, cx| {
        this.change_settings_font(Key::CellWidth, |font| font.cell_width = 90, cx);
    });
    cx.run_until_parked();
    let width = 0.9 * natural;
    let geometry = view.read_with(cx, |this, _| this.terminal.geometry);
    assert!((geometry.cell_width - width).abs() < 0.01);
    let after = columns(&view, cx);
    assert!(after > before, "{before} columns became {after}");
    let sent = next_message(
        &receipts,
        |message| matches!(message, ClientMessage::ClientShellResize { surface_size, .. } if surface_size.cols != before),
    );
    let ClientMessage::ClientShellResize { surface_size, .. } = sent else {
        unreachable!()
    };
    assert_eq!(surface_size.cols, after);
    settle(&view, cx, 10);

    let (geometry, viewport, hit) = view.read_with(cx, |this, _| {
        let terminal = &this.terminal;
        let surface = terminal.live.surface.as_deref();
        let surface = surface.unwrap_or_else(|| panic!("no frame"));
        let panes = terminal.geometry.framed_panes(surface);
        let first = terminal.geometry.cell_bounds(surface, (0, 1));
        let first = first.unwrap_or_else(|| panic!("no first cell"));
        let tap = first.origin + point(px(10.5 * width), px(1.));
        (
            terminal.geometry,
            terminal.viewport_size(&panes),
            terminal.geometry.cell_at(surface, tap, None),
        )
    });
    assert_eq!(hit, Some((10, 1)), "a tap on column 10's centre");
    assert_eq!(after, (f32::from(viewport.width) / width).floor() as u16);
    let at_ten = caret(&view, cx);
    settle(&view, cx, 0);
    let at_zero = caret(&view, cx);
    let moved = f32::from(at_ten.left() - at_zero.left());
    assert!((moved - 10. * width).abs() < 0.01, "caret moved {moved}");
    assert_eq!(at_ten.size.width, px(geometry.cell_width));

    let deadline = Instant::now() + Duration::from_secs(5);
    while !view.update(cx, |this, cx| {
        this.poll_settings(cx);
        this.settings.as_ref().is_some_and(SettingsHost::ready)
    }) {
        assert!(Instant::now() < deadline, "settings did not save");
        std::thread::sleep(Duration::from_millis(2));
    }
    let reopened = cx.new(Smoke::new);
    reopened.update(cx, |this, _| {
        let host = SettingsHost::open(root.clone()).unwrap_or_else(|e| panic!("{e}"));
        this.settings = Some(host);
    });
    while !reopened.update(cx, |this, cx| {
        this.poll_settings(cx);
        this.settings.as_ref().is_some_and(SettingsHost::ready)
    }) {
        assert!(Instant::now() < deadline, "settings did not load");
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(
        reopened.read_with(cx, |this, _| this.terminal.font.cell_width),
        90
    );
    drop((view, reopened));
    std::fs::remove_dir_all(root).unwrap_or_else(|e| panic!("{e}"));
}
