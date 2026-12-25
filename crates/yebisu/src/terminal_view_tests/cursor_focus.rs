//! The cursor looks inactive while keys go somewhere else.
use super::*;
use gpui::{Hsla, Pixels, Quad, Window};

const CURSOR: u32 = 0xd8dee9;

#[derive(Debug, PartialEq)]
enum Cursor {
    Filled,
    Hollow,
}

/// How the cell where the IME anchors its candidates is marked. GPUI paints an
/// outline as one quad a side.
fn cursor(view: &gpui::Entity<Smoke>, cx: &mut VisualTestContext) -> Vec<Cursor> {
    let cell = view.read_with(cx, |this, _| {
        this.terminal
            .geometry
            .cursor(this.terminal.live.surface.as_deref())
    });
    let mut marks = cx.update(|window, _| {
        window
            .painted_quads()
            .iter()
            .filter(|quad| covers(quad, cell, window))
            .filter_map(|quad| {
                let hollow = quad.background == gpui::transparent_black().into();
                let line = px(1.).scale(window.scale_factor());
                if quad.background == gpui::rgba((CURSOR << 8) | 0x80).into() {
                    Some(Cursor::Filled)
                } else if hollow
                    && quad.border_color == Hsla::from(rgb(CURSOR))
                    && quad.border_widths == gpui::Edges::all(line)
                {
                    Some(Cursor::Hollow)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
    });
    marks.dedup();
    marks
}

/// GPUI snaps a painted quad to device pixels.
fn covers(quad: &Quad, cell: Bounds<Pixels>, window: &Window) -> bool {
    let cell = cell.scale(window.scale_factor());
    let near = |a: gpui::ScaledPixels, b: gpui::ScaledPixels| (a - b).0.abs() <= 1.;
    near(quad.bounds.left(), cell.left())
        && near(quad.bounds.top(), cell.top())
        && near(quad.bounds.right(), cell.right())
        && near(quad.bounds.bottom(), cell.bottom())
}

fn focused(cx: &mut TestAppContext) -> (gpui::Entity<Smoke>, &mut VisualTestContext) {
    let (view, cx) = terminal(cx);
    cx.update(|window, cx| {
        view.update(cx, |this, cx| this.terminal_focus.focus(window, cx));
    });
    cx.run_until_parked();
    assert_eq!(cursor(&view, cx), [Cursor::Filled], "typing goes here");
    (view, cx)
}

/// Nothing but the activation itself asks for the redraws.
#[gpui::test]
fn issue_2020_the_cursor_is_hollow_while_another_window_is_active(cx: &mut TestAppContext) {
    let (view, cx) = focused(cx);
    cx.update(|_, app| {
        app.open_window(gpui::WindowOptions::default(), |window, app| {
            window.activate_window();
            app.new(|_| Empty)
        })
        .unwrap_or_else(|e| panic!("second window: {e}"));
    });
    cx.run_until_parked();
    assert!(!cx.update(|window, _| window.is_window_active()));
    assert_eq!(cursor(&view, cx), [Cursor::Hollow], "another app's turn");

    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    assert_eq!(cursor(&view, cx), [Cursor::Filled], "back in yebisu");
}

#[gpui::test]
fn issue_2020_the_cursor_is_hollow_while_settings_takes_the_keys(cx: &mut TestAppContext) {
    let (view, cx) = focused(cx);
    cx.update(|window, cx| {
        view.update(cx, |this, cx| this.begin_settings_modal(window, cx));
    });
    cx.run_until_parked();
    assert_eq!(cursor(&view, cx), [Cursor::Hollow], "Settings has the keys");

    cx.update(|window, cx| {
        view.update(cx, |this, cx| this.end_settings_modal(window, cx));
    });
    cx.run_until_parked();
    assert_eq!(cursor(&view, cx), [Cursor::Filled], "the terminal has them");
}
