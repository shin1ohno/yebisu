//! Presses through GPUI's real mouse dispatch and touch recognizer to the
//! terminal element: Shift extends a selection, and a tap neither copies nor
//! leaves anything to copy.
use crate::{
    app::Smoke,
    handoff_view::touch_selection_fixture::{
        PANE, Wire, cell, clipboard, connected, range, ready, received, selected, touch, writes,
    },
};
use gpui::{
    ClipboardItem, Entity, Modifiers, MouseButton, Pixels, Point, TestAppContext, TouchPhase,
    VisualTestContext, point, px,
};
use sheprd_client::protocol::{PaneSurfaceFrame, PaneSurfacePane};
use std::sync::Arc;

const PLAIN: Modifiers = Modifiers {
    control: false,
    alt: false,
    shift: false,
    platform: false,
    function: false,
};
const SHIFT: Modifiers = Modifiers {
    shift: true,
    ..PLAIN
};

/// Shows a surface `edit` changed, in the drawn copy and the mailbox.
fn show(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    edit: impl FnOnce(&mut PaneSurfaceFrame),
) {
    view.update(cx, |this, cx| {
        let Some(shown) = this.terminal.live.surface.as_ref() else {
            panic!("surface");
        };
        let mut surface = (**shown).clone();
        edit(&mut surface);
        let surface = Arc::new(surface);
        this.terminal.live.surface = Some(surface.clone());
        match this.terminal.link.inbox.lock() {
            Ok(mut live) => live.surface = Some(surface),
            Err(_) => panic!("inbox"),
        }
        cx.notify();
    });
    ready(view, cx);
}

/// Writes `text` over row `row` from its first column; the rest is blank.
fn write(surface: &mut PaneSurfaceFrame, row: u16, text: &str) {
    let width = usize::from(surface.frame.width);
    let start = usize::from(row) * width;
    let mut text = text.chars();
    for cell in &mut surface.frame.cells[start..start + width] {
        cell.symbol = text.next().unwrap_or(' ').to_string();
    }
}

/// A connected terminal with known letters on rows 2 to 6.
fn lettered<'a>(
    cx: &'a mut TestAppContext,
    host: &str,
) -> (Entity<Smoke>, &'a mut VisualTestContext, Wire) {
    let (view, cx, wire) = connected(cx, host);
    show(&view, cx, |surface| {
        for (row, text) in [
            (2, "abcdefghij"),
            (3, "klm"),
            (4, "nop"),
            (5, "qrstuvwxyz"),
            (6, "0123456789"),
        ] {
            write(surface, row, text);
        }
    });
    view.read_with(cx, |this, _| {
        assert!(this.handoff.drag_select, "Start: Drag is the default");
    });
    (view, cx, wire)
}

fn down(cx: &mut VisualTestContext, at: Point<Pixels>, modifiers: Modifiers) {
    cx.simulate_mouse_move(at, None, modifiers);
    cx.simulate_mouse_down(at, MouseButton::Left, modifiers);
}

fn click(cx: &mut VisualTestContext, at: Point<Pixels>, modifiers: Modifiers) {
    down(cx, at, modifiers);
    cx.simulate_mouse_up(at, MouseButton::Left, modifiers);
}

fn drag(cx: &mut VisualTestContext, from: Point<Pixels>, to: Point<Pixels>) {
    down(cx, from, PLAIN);
    cx.simulate_mouse_move(to, Some(MouseButton::Left), PLAIN);
    cx.simulate_mouse_up(to, MouseButton::Left, PLAIN);
}

fn put(cx: &mut VisualTestContext, text: &str) {
    cx.write_to_clipboard(ClipboardItem::new_string(text.into()));
}

/// Rows from (3, 2) to (4, 5) as Copy writes them.
fn rows_2_to_5(width: usize) -> String {
    format!(
        "{:<rest$}\n{:<width$}\n{:<width$}\nqrstu",
        "defghij",
        "klm",
        "nop",
        rest = width - 3
    )
}

#[gpui::test]
fn issue_1407_shift_click_extends_the_selection_from_its_anchor(cx: &mut TestAppContext) {
    let (view, cx, wire) = lettered(cx, "issue-1407");
    let at = |cx: &mut VisualTestContext, column, row| cell(&view, cx, column, row);
    let (start, end) = (at(cx, 3, 2), at(cx, 8, 2));
    drag(cx, start, end);
    assert_eq!(range(&view, cx), Some(((3, 2), (8, 2), false)));
    let below = at(cx, 4, 5);
    click(cx, below, SHIFT);
    assert_eq!(range(&view, cx), Some(((3, 2), (4, 5), false)));
    cx.simulate_keystrokes("cmd-c");
    assert_eq!(clipboard(cx), Some(rows_2_to_5(80)));
    // Held, the end follows the pointer; above the anchor it reaches back.
    down(cx, below, SHIFT);
    let above = at(cx, 1, 2);
    cx.simulate_mouse_move(above, Some(MouseButton::Left), SHIFT);
    cx.simulate_mouse_up(above, MouseButton::Left, SHIFT);
    assert_eq!(range(&view, cx), Some(((3, 2), (1, 2), false)));
    assert_eq!(selected(&view, cx).as_deref(), Some("bcd"));
    // Without Shift a click starts anew.
    click(cx, below, PLAIN);
    assert_eq!(range(&view, cx), Some(((4, 5), (4, 5), false)));
    assert_eq!(received(&view, cx, &wire), [], "a press reached the pane");
}

/// With Copy: On selection each Shift + click copies the longer range once.
#[gpui::test]
fn issue_1407_shift_click_copies_on_selection_once(cx: &mut TestAppContext) {
    let (view, cx, _wire) = lettered(cx, "issue-1407-copy");
    view.update(cx, |this, _| this.handoff.copy_on_select = true);
    let (start, end) = (cell(&view, cx, 3, 2), cell(&view, cx, 8, 2));
    drag(cx, start, end);
    assert_eq!(writes(&view, cx), 1);
    let below = cell(&view, cx, 4, 5);
    click(cx, below, SHIFT);
    assert_eq!(writes(&view, cx), 2);
    assert_eq!(clipboard(cx), Some(rows_2_to_5(80)));
}

/// Nothing selected, only a tap's cell, or a selection in another pane:
/// Shift + click is the press it is without Shift.
#[gpui::test]
fn issue_1407_shift_click_with_nothing_to_extend_is_an_ordinary_press(cx: &mut TestAppContext) {
    let (view, cx, _wire) = lettered(cx, "issue-1407-none");
    let passive =
        |cx: &mut VisualTestContext| view.read_with(cx, |this, _| this.handoff.passive_highlight);
    for (column, row) in [(4, 5), (6, 3)] {
        let at = cell(&view, cx, column, row);
        click(cx, at, SHIFT);
        assert_eq!(
            range(&view, cx),
            Some(((column, row), (column, row), false))
        );
        assert!(passive(cx), "({column}, {row}): no tap");
    }
    show(&view, cx, |surface| {
        surface.panes = crate::mock_peer::split::panes(80, 24, [false; 2], false);
    });
    // Mapped by the view's own geometry: a split draws its panes apart.
    let inside = |cx: &mut VisualTestContext, pane: usize| {
        view.read_with(cx, |this, _| {
            let Some(surface) = this.terminal.live.surface.as_ref() else {
                panic!("surface");
            };
            let placements = this.terminal.geometry.framed_panes(surface);
            placements[pane].body.origin + point(px(12.), px(12.))
        })
    };
    let (left, right) = (inside(cx, 0), inside(cx, 1));
    drag(cx, left, left + point(px(60.), px(0.)));
    let Some((anchor, end, _)) = range(&view, cx) else {
        panic!("no selection in the left pane");
    };
    assert_ne!(anchor, end);
    // Read before the lift: a tap on another pane then focuses that pane.
    down(cx, right, SHIFT);
    let Some((anchor, end, _)) = range(&view, cx) else {
        panic!("no press in the right pane");
    };
    assert_eq!(anchor, end, "extended across panes");
    assert!(anchor.0 >= 40, "not in the right pane: {anchor:?}");
    cx.simulate_mouse_up(right, MouseButton::Left, SHIFT);
}

#[gpui::test]
fn issue_276_copy_on_selection_copies_a_drag_once_and_never_a_tap(cx: &mut TestAppContext) {
    let (view, cx, _wire) = lettered(cx, "issue-276");
    view.update(cx, |this, _| this.handoff.copy_on_select = true);
    put(cx, "untouched");
    let at = cell(&view, cx, 3, 2);
    click(cx, at, PLAIN);
    ready(&view, cx);
    for phase in [TouchPhase::Started, TouchPhase::Ended] {
        let at = cell(&view, cx, 6, 5);
        touch(cx, 1, phase, at);
    }
    assert_eq!(range(&view, cx), Some(((6, 5), (6, 5), false)), "no tap");
    assert_eq!(clipboard(cx).as_deref(), Some("untouched"));
    assert_eq!(writes(&view, cx), 0);
    let (start, end) = (cell(&view, cx, 1, 2), cell(&view, cx, 4, 2));
    let outside = point(px(2.), end.y);
    down(cx, start, PLAIN);
    cx.simulate_mouse_move(end, Some(MouseButton::Left), PLAIN);
    assert_eq!(writes(&view, cx), 0, "copied while held");
    cx.simulate_mouse_up(outside, MouseButton::Left, PLAIN);
    assert_eq!(writes(&view, cx), 1);
    assert_eq!(clipboard(cx).as_deref(), Some("bcde"));
    cx.simulate_mouse_move(start, None, PLAIN);
    assert_eq!(writes(&view, cx), 1, "copied after the release");
}

#[gpui::test]
fn issue_217_command_c_after_a_tap_leaves_the_clipboard_alone(cx: &mut TestAppContext) {
    let (view, cx, wire) = lettered(cx, "issue-217");
    let (start, end) = (cell(&view, cx, 0, 2), cell(&view, cx, 2, 2));
    drag(cx, start, end);
    cx.simulate_keystrokes("cmd-c");
    assert_eq!(clipboard(cx).as_deref(), Some("abc"));
    put(cx, "other app");
    let offered = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            view.update(cx, |this, _| {
                this.native_edit_availability(window)
                    .is_some_and(|edits| edits.copy)
            })
        })
    };
    let at = cell(&view, cx, 3, 5);
    click(cx, at, PLAIN);
    assert_eq!(range(&view, cx), Some(((3, 5), (3, 5), false)), "no tap");
    assert!(!offered(cx), "the edit menu offers Copy after a tap");
    cx.simulate_keystrokes("cmd-c");
    cx.simulate_keystrokes("cmd-alt-c");
    assert_eq!(clipboard(cx).as_deref(), Some("other app"));
    assert_eq!(writes(&view, cx), 1, "from the first copy only");
    // A cell chosen in Select mode is a selection, also on the tapped cell
    // and once typing went on with its highlight kept.
    view.update(cx, |this, _| {
        this.handoff.keep_highlight_on_key = true;
        this.toggle_selection();
    });
    ready(&view, cx);
    click(cx, at, PLAIN);
    assert!(offered(cx), "Select mode's cell is not offered");
    cx.simulate_keystrokes("cmd-c");
    assert_eq!(clipboard(cx).as_deref(), Some("t"));
    put(cx, "other app");
    view.update(cx, |this, _| this.handoff.resume_typing());
    assert!(view.read_with(cx, |this, _| this.handoff.passive_highlight));
    cx.simulate_keystrokes("cmd-c");
    assert_eq!(clipboard(cx).as_deref(), Some("t"), "the kept highlight");
    assert_eq!(received(&view, cx, &wire), [], "Command-C reached the pane");
}

#[gpui::test]
fn issue_717_a_drag_over_a_program_that_reads_the_mouse_still_copies(cx: &mut TestAppContext) {
    const TEXT: &str = "debian-copy-20-chars";
    let (view, cx, wire) = connected(cx, "issue-717");
    show(&view, cx, |surface| {
        write(surface, 3, TEXT);
        for pane in &mut surface.panes {
            pane.mouse_reporting = true;
        }
        assert!(matches!(&surface.panes[..], [PaneSurfacePane { pane_id, .. }] if pane_id == PANE));
    });
    put(cx, "sentinel");
    let (start, end) = (cell(&view, cx, 0, 3), cell(&view, cx, 19, 3));
    drag(cx, start, end);
    cx.simulate_keystrokes("cmd-c");
    assert_eq!(clipboard(cx).as_deref(), Some(TEXT));
    assert_eq!(writes(&view, cx), 1);
    assert_eq!(received(&view, cx, &wire), [], "the drag reached the pane");
}
