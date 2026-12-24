//! #1838: a drag inside a popup terminal selects the popup's text, by
//! pointer, by touch and hold, and in Select mode. The pane under it is all
//! "x", so a range taken from the pane shows.
use super::touch_selection_fixture::*;
use crate::app::Smoke;
use gpui::{
    Bounds, Entity, Modifiers, MouseButton, Pixels, TestAppContext, TouchPhase, VisualTestContext,
};
use sheprd_client::protocol::ClientShellPopupSurface;
use std::{sync::Arc, time::Duration};

const ROWS: [&str; 2] = ["alpha beta", "gamma delta"];

fn show_popup(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    view.update(cx, |this, cx| {
        let Some(shown) = this.terminal.live.surface.as_ref() else {
            panic!("surface");
        };
        let mut surface = (**shown).clone();
        for cell in &mut surface.frame.cells {
            cell.symbol = "x".into();
            cell.skip = false;
        }
        let mut frame = surface.frame.clone();
        (frame.width, frame.height) = (20, 4);
        frame.cells.truncate(80);
        for (index, cell) in frame.cells.iter_mut().enumerate() {
            let text = ROWS.get(index / 20).copied().unwrap_or_default();
            cell.symbol = text.get(index % 20..index % 20 + 1).unwrap_or(" ").into();
        }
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
        let surface = Arc::new(surface);
        this.terminal.live.surface = Some(surface.clone());
        match this.terminal.link.inbox.lock() {
            Ok(mut live) => live.surface = Some(surface),
            Err(_) => panic!("inbox"),
        }
        cx.notify();
    });
    cx.run_until_parked();
    ready(view, cx);
}

/// Where the popup's cell is drawn.
fn popup_cell(view: &Entity<Smoke>, cx: &mut VisualTestContext, at: (u16, u16)) -> Bounds<Pixels> {
    view.read_with(cx, |this, _| {
        let surface = this.terminal.live.surface.as_ref()?;
        this.terminal.geometry.cell_bounds(surface, at)
    })
    .unwrap_or_else(|| panic!("{at:?} is not drawn"))
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Drag {
    Pointer,
    HeldFinger,
    SelectMode,
}

#[gpui::test]
fn issue_1838_a_drag_in_a_popup_selects_the_popups_text(cx: &mut TestAppContext) {
    for by in [Drag::Pointer, Drag::HeldFinger, Drag::SelectMode] {
        let (view, cx, _wire) = connected(cx, "popup-selection");
        view.update(cx, |this, _| this.handoff.drag_select = true);
        show_popup(&view, cx);
        if by == Drag::SelectMode {
            select_on(&view, cx);
        }
        let first = popup_cell(&view, cx, (0, 0));
        let from = first.center();
        let to = popup_cell(&view, cx, (4, 1)).center();
        if by == Drag::Pointer {
            cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
            cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
            cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
        } else {
            touch(cx, 80, TouchPhase::Started, from);
            if by == Drag::HeldFinger {
                cx.executor().advance_clock(Duration::from_millis(501));
                cx.run_until_parked();
            }
            touch(cx, 80, TouchPhase::Moved, to);
            touch(cx, 80, TouchPhase::Ended, to);
        }
        cx.run_until_parked();
        assert_eq!(range(&view, cx), Some(((0, 0), (4, 1), false)), "{by:?}");
        view.update(cx, |this, cx| this.copy_selection(cx));
        let copied = clipboard(cx).unwrap_or_default();
        let lines = copied.lines().map(str::trim_end).collect::<Vec<_>>();
        assert_eq!(lines, ["alpha beta", "gamma"], "{by:?}");
        assert_eq!(popup_cell(&view, cx, (0, 0)), first, "{by:?}: popup moved");
    }
}
