//! Reports about panes that apply to Resize mode, Close Pane and the lines
//! between panes, on the drawn tab of three panes.
use super::*;
use crate::shell::herdr2_frame::panes::{FOCUSED_EDGE, SIDE_BY_SIDE_LINE};
use std::collections::BTreeSet;

fn redraw(cx: &mut VisualTestContext) {
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
}

fn resize_mode(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    view.update(cx, |this, cx| {
        this.run_action(Command::ResizeMode)
            .unwrap_or_else(|e| panic!("resize mode: {e}"));
        cx.notify();
    });
    redraw(cx);
}

fn press(cx: &mut VisualTestContext, position: Point<Pixels>) {
    cx.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position,
        modifiers: Modifiers::none(),
        click_count: 1,
        first_mouse: false,
    });
}

fn move_held(cx: &mut VisualTestContext, position: Point<Pixels>) {
    cx.simulate_event(MouseMoveEvent {
        position,
        pressed_button: Some(MouseButton::Left),
        modifiers: Modifiers::none(),
    });
}

fn release(cx: &mut VisualTestContext, position: Point<Pixels>) {
    cx.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position,
        modifiers: Modifiers::none(),
        click_count: 1,
    });
}

#[gpui::test]
fn issue_1820_a_line_follows_the_pointer_over_the_resize_bar(cx: &mut TestAppContext) {
    let (view, cx, _wire) = three(cx, "panes-over-bar");
    let (start, line) = line_middle(&view, cx, 0);
    resize_mode(&view, cx);
    let done = cx
        .debug_bounds("pane-resize-done")
        .unwrap_or_else(|| panic!("Done is not drawn"))
        .center();
    press(cx, start);
    move_held(cx, done);
    view.read_with(cx, |this, _| {
        let drag = this.shell.panes.drag.clone();
        assert_eq!(
            drag.map(|drag| drag.at),
            this.cell_along(pane_tree::Axis::Row, done),
            "the line stopped where the bar begins"
        );
    });
    // Outside the terminal column too, where the layer is not.
    let outside = point(px(1.), start.y);
    move_held(cx, outside);
    view.read_with(cx, |this, _| {
        assert_eq!(
            this.shell.panes.drag.as_ref().map(|drag| drag.at),
            this.cell_along(pane_tree::Axis::Row, outside)
        );
    });
    release(cx, done);
    view.read_with(cx, |this, _| {
        assert!(this.shell.panes.drag.is_none(), "the line is still held");
        assert!(this.shell.panes.resize.is_some(), "Done was not tapped");
    });
    pump(&view, cx, "line moved", |this| {
        root_line(this).is_some_and(|at| at + 5 < line)
    });
}

#[gpui::test]
fn issue_1489_a_quick_drag_of_a_line_selects_no_text(cx: &mut TestAppContext) {
    let (view, cx, _wire) = three(cx, "panes-quick-drag");
    cx.update(|window, _| window.activate_window());
    view.update(cx, |this, _| this.handoff.drag_select = true);
    settle(&view, cx);
    let focused = view.read_with(cx, |this, _| focused_tab(this));
    // Just past the line, and over the first text of the pane beside it: a
    // handle reaches 22 pt to each side.
    for beside in [3., 18.] {
        let (line, at) = line_middle(&view, cx, 0);
        let from = point(line.x + px(beside), line.y);
        let to = point(from.x + px(80.), from.y);
        resize_mode(&view, cx);
        let nothing_selected = |cx: &mut VisualTestContext, when: &str| {
            view.read_with(cx, |this, _| {
                assert!(this.handoff.selection.is_none(), "{beside}: {when}");
                assert_eq!(this.handoff.clipboard_writes, 0, "{beside}: {when}");
            });
        };
        press(cx, from);
        nothing_selected(cx, "press");
        // One event for the whole way, as a quick flick of a trackpad sends.
        move_held(cx, to);
        nothing_selected(cx, "move");
        release(cx, to);
        nothing_selected(cx, "release");
        pump(&view, cx, "line moved", |this| {
            root_line(this).is_some_and(|line| line > at + 5)
        });
        nothing_selected(cx, "the new layout");
        view.read_with(cx, |this, _| assert_eq!(focused_tab(this), focused));
        resize_mode(&view, cx);
        settle(&view, cx);
    }
    // The same gesture at the same distance selects once Resize mode is off.
    let (line, _) = line_middle(&view, cx, 0);
    let from = point(line.x + px(18.), line.y);
    press(cx, from);
    move_held(cx, point(from.x + px(80.), from.y));
    view.read_with(cx, |this, _| {
        assert!(
            this.handoff.selection.is_some(),
            "the gesture never selects"
        );
    });
}

/// The cells of the lines between panes drawn in the focus colour.
fn accent(this: &Smoke) -> BTreeSet<(u16, u16)> {
    let Some(surface) = this.terminal.live.surface.as_ref() else {
        return BTreeSet::new();
    };
    let width = usize::from(surface.frame.width);
    surface
        .frame
        .cells
        .iter()
        .enumerate()
        .filter(|(_, cell)| cell.fg == FOCUSED_EDGE && cell.symbol == SIDE_BY_SIDE_LINE)
        .map(|(index, _)| ((index % width) as u16, (index / width) as u16))
        .collect()
}

/// Every accent cell lies on an edge of the focused pane.
fn accent_beside_focus(this: &Smoke) -> bool {
    let cells = accent(this);
    let Some(pane) = this
        .terminal
        .live
        .surface
        .as_ref()
        .and_then(|surface| surface.panes.iter().find(|pane| pane.focused))
    else {
        return false;
    };
    let rect = pane.rect;
    !cells.is_empty()
        && cells
            .iter()
            .all(|(x, _)| x + 1 == rect.x || *x == rect.x + rect.width)
}

/// Waits until the size drawn is the one the window asked for: the frame
/// has not changed for a while.
fn settle(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    let mut last = None;
    let mut same = 0;
    while same < 10 {
        redraw(cx);
        std::thread::sleep(Duration::from_millis(20));
        let now = view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            let surface = this.terminal.live.surface.as_ref();
            surface.map(|s| (s.frame.width, s.frame.height, s.surface_revision))
        });
        same = if now == last { same + 1 } else { 0 };
        last = now;
    }
}

/// Opens the palette over the tab, after Next Pane when `next`: the accent
/// line beside the focused pane is the same before and while it is open.
fn palette_keeps_the_focus_line(cx: &mut TestAppContext, host: &str, next: bool) {
    let (view, cx, _wire) = three(cx, host);
    cx.update(|window, _| window.activate_window());
    settle(&view, cx);
    if next {
        let last = view.read_with(cx, |this, _| (focused_tab(this).0, accent(this)));
        view.update(cx, |this, _| {
            this.run_action(Command::NextPane)
                .unwrap_or_else(|e| panic!("next pane: {e}"));
        });
        pump(&view, cx, "next pane", |this| focused_tab(this).0 != last.0);
        settle(&view, cx);
        assert_ne!(view.read_with(cx, |this, _| accent(this)), last.1);
    }
    let before = view.read_with(cx, |this, _| {
        assert!(accent_beside_focus(this), "{:?}", accent(this));
        accent(this)
    });
    let revision = view.read_with(cx, |this, _| {
        let surface = this.terminal.live.surface.as_ref();
        surface.map(|surface| surface.surface_revision)
    });
    cx.update(|window, app| {
        view.update(app, |this, cx| {
            this.terminal_focus.focus(window, cx);
            this.toggle_palette(window, cx)
                .unwrap_or_else(|e| panic!("palette: {e}"));
        });
    });
    // Frames keep coming while it is open: any resize publishes one.
    view.update(cx, |this, _| {
        let frame = this.terminal.live.surface.as_ref().map(|s| &s.frame);
        let (cols, rows) = frame.map_or((0, 0), |frame| (frame.width, frame.height));
        let size = sheprd_backend::Size::new(cols, rows).unwrap_or_else(|e| panic!("{e}"));
        this.try_core_command(crate::core::Command::Resize(size))
            .unwrap_or_else(|e| panic!("resize: {e}"));
    });
    pump(&view, cx, "a new frame", |this| {
        let surface = this.terminal.live.surface.as_ref();
        surface.map(|surface| surface.surface_revision) != revision
    });
    settle(&view, cx);
    view.read_with(cx, |this, _| {
        assert!(this.actions.palette.is_open(), "the palette closed");
        assert_eq!(accent(this), before, "the focus line left the pane");
    });
}

#[gpui::test]
fn issue_1351_the_focus_line_stays_while_the_palette_has_the_keyboard(cx: &mut TestAppContext) {
    palette_keeps_the_focus_line(cx, "panes-focus-line", false);
}

#[gpui::test]
fn issue_1351_the_focus_line_follows_the_next_pane_under_the_palette(cx: &mut TestAppContext) {
    palette_keeps_the_focus_line(cx, "panes-focus-next", true);
}

fn killed(wire: &Wire) -> bool {
    std::thread::sleep(Duration::from_millis(300));
    wire.try_iter().any(|(channel, bytes)| {
        channel == 0 && String::from_utf8_lossy(&bytes).contains("terminal.kill")
    })
}

/// Two cores give out the same short ids, so a question about `t4` of one
/// must not end `t4` of the other.
#[gpui::test]
fn issue_2010_close_pane_never_ends_the_same_id_on_another_host(cx: &mut TestAppContext) {
    let (view, cx, first) = three(cx, "panes-host-a");
    let ask = view.update(cx, |this, _| {
        this.run_action(Command::ClosePane)
            .unwrap_or_else(|e| panic!("close: {e}"));
        this.shell
            .panes
            .close
            .clone()
            .unwrap_or_else(|| panic!("no question"))
    });
    let second = grow(&view, cx, "panes-host-b");
    view.update(cx, |this, _| {
        assert!(
            focused_tab(this).1.contains(&ask.pane),
            "the second host has no {}",
            ask.pane
        );
        this.shell.panes.close = Some(ask.clone());
        let error = this.confirm_close_pane().err().map(|e| e.to_string());
        assert!(
            error
                .as_deref()
                .is_some_and(|e| e.contains(CLOSE_TARGET_CHANGED)),
            "{error:?}"
        );
    });
    assert!(!killed(&first) && !killed(&second), "a terminal was ended");
    // Asked on this host, the same id closes here.
    view.update(cx, |this, _| {
        this.ask_close_pane(ask.pane.clone());
        this.confirm_close_pane()
            .unwrap_or_else(|e| panic!("confirm: {e}"));
    });
    pump(&view, cx, "closed", |this| drawn_panes(this) == 2);
    assert!(killed(&second) && !killed(&first));
}
