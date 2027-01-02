//! Reports about panes that apply to Resize mode, Close Pane and the lines
//! between panes, on the drawn tab of three panes.
use super::*;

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

/// The release of a held line can be lost (the window lost the pointer). The
/// next press elsewhere must not carry the line along.
#[gpui::test]
fn issue_1820_a_press_elsewhere_lets_go_of_a_line_whose_release_was_lost(cx: &mut TestAppContext) {
    let (view, cx, _wire) = three(cx, "panes-lost-release");
    settle(&view, cx);
    let (start, line) = line_middle(&view, cx, 0);
    resize_mode(&view, cx);
    press(cx, start);
    move_held(cx, point(start.x + px(40.), start.y));
    assert!(view.read_with(cx, |this, _| this.shell.panes.drag.is_some()));
    let outside = point(px(1.), start.y);
    press(cx, outside);
    move_held(cx, point(px(9.), start.y));
    release(cx, point(px(9.), start.y));
    settle(&view, cx);
    view.read_with(cx, |this, _| {
        assert!(this.shell.panes.drag.is_none());
        assert_eq!(root_line(this), Some(line), "the line was carried along");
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

/// The outline of each pane, in pane order, as the last frame placed it.
fn outlines(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Vec<gpui::Bounds<Pixels>> {
    view.read_with(cx, |this, _| {
        let surface = this.terminal.live.surface.as_deref();
        let surface = surface.unwrap_or_else(|| panic!("surface"));
        let panes = this.terminal.geometry.framed_panes(surface);
        panes.iter().map(|pane| pane.outline).collect()
    })
}

/// The panes whose painted border has the focus colour.
fn accented(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Vec<usize> {
    redraw(cx);
    let outlines = outlines(view, cx);
    assert_eq!(outlines.len(), 3, "three panes are drawn");
    let accent: gpui::Hsla = gpui::rgb(crate::shell::style::color::ACCENT).into();
    cx.update(|window, _| {
        let scale = window.scale_factor();
        let snap = |at: Point<Pixels>| at.map(|v| window.pixel_snap(v).scale(scale));
        let quads = window.painted_quads();
        let accented = |outline: &gpui::Bounds<Pixels>| {
            let (from, to) = (snap(outline.origin), snap(outline.bottom_right()));
            let at = gpui::Bounds::from_corners(from, to);
            let quad = quads.iter().find(|quad| quad.bounds == at);
            quad.unwrap_or_else(|| panic!("no border at {outline:?}"))
                .border_color
                == accent
        };
        let panes = outlines.iter().enumerate();
        panes
            .filter(|(_, outline)| accented(outline))
            .map(|(index, _)| index)
            .collect()
    })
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

/// Opens the palette over the tab, after Next Pane when `next`: the painted
/// border of the focused pane is the same before and while it is open.
fn palette_keeps_the_focus_line(cx: &mut TestAppContext, host: &str, next: bool) {
    let (view, cx, _wire) = three(cx, host);
    cx.update(|window, app| {
        window.activate_window();
        view.update(app, |this, cx| this.terminal_focus.focus(window, cx));
    });
    settle(&view, cx);
    let mut focused = view.read_with(cx, |this, _| focused_tab(this).0);
    assert_eq!(accented(&view, cx), [focused]);
    if next {
        let last = focused;
        view.update(cx, |this, _| {
            this.run_action(Command::NextPane)
                .unwrap_or_else(|e| panic!("next pane: {e}"));
        });
        pump(&view, cx, "next pane", |this| focused_tab(this).0 != last);
        settle(&view, cx);
        focused = view.read_with(cx, |this, _| focused_tab(this).0);
        assert_eq!(accented(&view, cx), [focused]);
    }
    let toggle = |cx: &mut VisualTestContext| {
        cx.update(|window, app| {
            view.update(app, |this, cx| {
                this.toggle_palette(window, cx)
                    .unwrap_or_else(|e| panic!("palette: {e}"));
            });
        });
    };
    toggle(cx);
    settle(&view, cx);
    view.read_with(cx, |this, _| {
        assert!(this.actions.palette.is_open(), "the palette closed");
    });
    assert_eq!(accented(&view, cx), [focused], "under the palette");
    // A sheet of its own has nothing to do with the pane (#362).
    toggle(cx);
    view.update(cx, |this, cx| assert!(this.open_hosts(cx)));
    assert!(accented(&view, cx).is_empty(), "under the Hosts sheet");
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

/// The name a Herdr 2 terminal was given is on its pane's painted border,
/// not only in the list (#747).
#[gpui::test]
fn issue_747_a_given_name_is_painted_on_the_pane(cx: &mut TestAppContext) {
    let (view, cx, _wire) = three(cx, "panes-given-name");
    settle(&view, cx);
    // Each name's background is as wide as the name.
    let widths = |cx: &mut VisualTestContext| {
        redraw(cx);
        let outlines = outlines(&view, cx);
        cx.update(|window, _| {
            let scale = window.scale_factor();
            let quads = window.painted_quads();
            let width = |outline: &gpui::Bounds<Pixels>| {
                let corner = outline.origin
                    + point(px(crate::shell::style::metric::PANE_NAME_INSET), px(-10.));
                let corner = corner.map(|v| window.pixel_snap(v).scale(scale));
                let quad = quads.iter().find(|quad| quad.bounds.origin == corner);
                quad.unwrap_or_else(|| panic!("no name at {corner:?}"))
                    .bounds
                    .size
                    .width
            };
            outlines.iter().map(width).collect::<Vec<_>>()
        })
    };
    let before = widths(cx);
    let first = view.read_with(cx, |this, _| focused_tab(this).1[0].clone());
    view.read_with(cx, |this, _| {
        let core = this.terminal.core.as_ref();
        let core = core.unwrap_or_else(|| panic!("session"));
        core.statuses_mailbox()
            .publish_names(&[(&first, "fix the login form of the shop")]);
    });
    let after = widths(cx);
    assert!(after[0] > before[0], "{before:?} {after:?}");
    assert_eq!(after[1..], before[1..], "another pane took the name");
}
