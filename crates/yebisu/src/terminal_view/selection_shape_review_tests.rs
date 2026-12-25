//! What happens to a block, and to Select All, once something else goes on:
//! output beside them, a press that selects nothing, a finger, a cover.
use super::tests::{Menu, OPTION, PLAIN, Seen, blank, click, show, showing, write};
use crate::{
    app::Smoke,
    edit_menu::{EditAction, MenuToken},
    handoff_view::touch_selection_fixture::{
        PANE, Wire, clipboard, connected, drag as finger, pump, range, ready, received, select_on,
        touch,
    },
};
use gpui::{
    ClipboardItem, Entity, Modifiers, MouseButton, Pixels, Point, TestAppContext, TouchPhase,
    VisualTestContext, point, px, size,
};
use sheprd_client::protocol::{ClientShellPopupSurface, PaneSurfaceFrame, SurfaceRect};
use std::time::Duration;

const TABLE: [(u16, &str); 3] = [(3, "a one b"), (4, "c two d"), (5, "e six f")];

/// The centre of a drawn cell, wherever its pane puts it.
fn at(view: &Entity<Smoke>, cx: &mut VisualTestContext, cell: (u16, u16)) -> Point<Pixels> {
    view.read_with(cx, |this, _| {
        let surface = this.terminal.live.surface.as_ref()?;
        this.terminal.geometry.cell_bounds(surface, cell)
    })
    .unwrap_or_else(|| panic!("{cell:?} is not drawn"))
    .center()
}

fn pull(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    from: (u16, u16),
    to: (u16, u16),
    modifiers: Modifiers,
) {
    let (from, to) = (at(view, cx, from), at(view, cx, to));
    cx.simulate_mouse_move(from, None, modifiers);
    cx.simulate_mouse_down(from, MouseButton::Left, modifiers);
    cx.simulate_mouse_move(to, Some(MouseButton::Left), modifiers);
    cx.simulate_mouse_up(to, MouseButton::Left, modifiers);
}

/// What Copy writes now; None when it leaves the clipboard alone.
fn copied(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Option<String> {
    cx.write_to_clipboard(ClipboardItem::new_string("before".into()));
    view.update(cx, |this, cx| this.copy_selection(cx));
    clipboard(cx).filter(|text| text != "before")
}

/// The left pane is 30 columns wide and focused, the right one starts at 31.
fn two_panes(surface: &mut PaneSurfaceFrame) {
    let mut left = surface.panes[0].clone();
    let mut right = left.clone();
    let whole = left.rect;
    left.rect = SurfaceRect { width: 30, ..whole };
    right.rect = SurfaceRect {
        x: 31,
        width: whole.width - 31,
        ..whole
    };
    (left.inner_rect, right.inner_rect) = (left.rect, right.rect);
    (right.pane_id, right.focused) = ("w1:p2".into(), false);
    surface.panes = vec![left, right];
}

fn split<'a>(
    cx: &'a mut TestAppContext,
    host: &str,
) -> (Entity<Smoke>, &'a mut VisualTestContext, Wire) {
    let (view, cx, wire) = connected(cx, host);
    cx.simulate_resize(size(px(1800.), px(1000.)));
    show(&view, cx, |surface| {
        blank(surface);
        two_panes(surface);
        for (row, text) in TABLE {
            write(surface, (0, row), text);
            write(surface, (31, row), "right");
        }
    });
    (view, cx, wire)
}

#[gpui::test]
fn issue_1343_output_beside_a_block_keeps_it_and_output_in_it_ends_it(cx: &mut TestAppContext) {
    let (view, cx, _wire) = showing(cx, "block-output", &TABLE);
    // Whichever corner the drag began at.
    for (from, to) in [
        ((2, 3), (4, 5)),
        ((4, 5), (2, 3)),
        ((4, 3), (2, 5)),
        ((2, 5), (4, 3)),
    ] {
        pull(&view, cx, from, to, OPTION);
        for (row, column) in [(3, 0), (3, 6), (4, 0), (4, 6), (5, 0), (5, 6)] {
            show(&view, cx, |surface| write(surface, (column, row), "#"));
        }
        assert_eq!(
            copied(&view, cx).as_deref(),
            Some("one\ntwo\nsix"),
            "{from:?} {to:?}: a column beside the block changed"
        );
        for (row, column) in [(3, 2), (4, 3), (5, 4)] {
            pull(&view, cx, from, to, OPTION);
            show(&view, cx, |surface| write(surface, (column, row), "#"));
            assert_eq!(
                copied(&view, cx),
                None,
                "{from:?} {to:?}: ({column}, {row})"
            );
            show(&view, cx, |surface| {
                for (row, text) in TABLE {
                    write(surface, (0, row), text);
                }
            });
        }
    }
}

#[gpui::test]
fn issue_1343_output_in_the_next_pane_ends_no_selection(cx: &mut TestAppContext) {
    let (view, cx, _wire) = split(cx, "selection-neighbour");
    for (modifiers, text) in [
        (OPTION, "one\ntwo"),
        (PLAIN, "one b                       \nc two"),
    ] {
        pull(&view, cx, (2, 3), (4, 4), modifiers);
        for text in ["other", "right"] {
            show(&view, cx, |surface| write(surface, (31, 3), text));
        }
        assert_eq!(copied(&view, cx).as_deref(), Some(text));
    }
}

#[gpui::test]
fn issue_1343_a_block_stays_in_its_pane(cx: &mut TestAppContext) {
    let (view, cx, _wire) = split(cx, "block-border");
    pull(&view, cx, (2, 3), (33, 4), OPTION);
    assert_eq!(range(&view, cx), Some(((2, 3), (29, 4), false)));
    assert_eq!(copied(&view, cx).as_deref(), Some("one b\ntwo d"));
}

/// A press that starts no selection leaves the one there is as it was.
#[gpui::test]
fn issue_1343_a_press_between_panes_keeps_a_block_a_block(cx: &mut TestAppContext) {
    let (view, cx, _wire) = split(cx, "block-gap");
    pull(&view, cx, (2, 3), (4, 5), OPTION);
    let before = range(&view, cx);
    let (left, right) = (at(&view, cx, (29, 4)), at(&view, cx, (31, 4)));
    let gap = view.read_with(cx, |this, _| {
        let surface = this.terminal.live.surface.as_ref()?;
        let mut x = left.x;
        while x < right.x {
            let at = point(x, left.y);
            if this.terminal.geometry.cell_at(surface, at, None).is_none() {
                return Some(at);
            }
            x += px(1.);
        }
        None
    });
    let gap = gap.unwrap_or_else(|| panic!("no gap between the panes"));
    click(cx, gap, 1);
    assert_eq!(range(&view, cx), before);
    assert_eq!(copied(&view, cx).as_deref(), Some("one\ntwo\nsix"));
}

#[gpui::test]
fn issue_1343_shift_click_extends_a_block_as_a_block(cx: &mut TestAppContext) {
    let (view, cx, _wire) = showing(cx, "block-shift", &TABLE);
    pull(&view, cx, (2, 3), (4, 4), OPTION);
    let to = at(&view, cx, (3, 5));
    cx.simulate_mouse_move(to, None, Modifiers::shift());
    cx.simulate_mouse_down(to, MouseButton::Left, Modifiers::shift());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::shift());
    assert_eq!(copied(&view, cx).as_deref(), Some("on\ntw\nsi"));
    // A word is extended cell by cell.
    let word = at(&view, cx, (2, 3));
    click(cx, word, 2);
    cx.simulate_mouse_down(to, MouseButton::Left, Modifiers::shift());
    let on = at(&view, cx, (2, 5));
    cx.simulate_mouse_move(on, Some(MouseButton::Left), Modifiers::shift());
    cx.simulate_mouse_up(on, MouseButton::Left, Modifiers::shift());
    assert_eq!(range(&view, cx), Some(((2, 3), (2, 5), false)));
}

/// A finger's range from the block's own first cell is no block.
#[gpui::test]
fn issue_1343_a_finger_after_a_block_selects_text(cx: &mut TestAppContext) {
    for held in [false, true] {
        let (view, cx, _wire) = showing(cx, "block-finger", &TABLE);
        pull(&view, cx, (2, 3), (4, 5), OPTION);
        let (from, to) = (at(&view, cx, (2, 3)), at(&view, cx, (4, 4)));
        if held {
            ready(&view, cx);
            touch(cx, 31, TouchPhase::Started, from);
            cx.executor().advance_clock(Duration::from_millis(1000));
            cx.run_until_parked();
            touch(cx, 31, TouchPhase::Moved, to);
            touch(cx, 31, TouchPhase::Ended, to);
        } else {
            select_on(&view, cx);
            finger(&view, cx, 32, from, &[to]);
        }
        cx.run_until_parked();
        assert_eq!(
            range(&view, cx),
            Some(((2, 3), (4, 4), false)),
            "held {held}"
        );
        let text = copied(&view, cx).unwrap_or_default();
        assert!(text.ends_with("\nc two"), "held {held}: {text:?}");
    }
}

#[gpui::test]
fn issue_1343_a_block_is_a_block_after_a_sheet(cx: &mut TestAppContext) {
    let (view, cx, _wire) = showing(cx, "block-cover", &TABLE);
    pull(&view, cx, (2, 3), (4, 5), OPTION);
    cx.update(|window, cx| view.update(cx, |this, cx| this.begin_settings_modal(window, cx)));
    cx.run_until_parked();
    pump(&view, cx, |this| this.handoff.selection.is_none());
    cx.simulate_keystrokes("ctrl-shift-c");
    assert_ne!(clipboard(cx).as_deref(), Some("one\ntwo\nsix"));
    cx.update(|window, cx| view.update(cx, |this, cx| this.end_settings_modal(window, cx)));
    pump(&view, cx, |this| this.handoff.selection.is_some());
    assert_eq!(copied(&view, cx).as_deref(), Some("one\ntwo\nsix"));
}

#[gpui::test]
fn issue_1343_a_block_in_a_popup_is_the_popups(cx: &mut TestAppContext) {
    let (view, cx, _wire) = showing(cx, "block-popup", &[(0, "under it"), (1, "under it")]);
    show(&view, cx, |surface| {
        let mut frame = surface.frame.clone();
        (frame.width, frame.height) = (20, 4);
        frame.cells.truncate(80);
        for (index, cell) in frame.cells.iter_mut().enumerate() {
            let text = ["alpha beta", "gamma rays"];
            let text = text.get(index / 20).copied().unwrap_or_default();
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
    });
    pull(&view, cx, (6, 0), (9, 1), OPTION);
    assert_eq!(copied(&view, cx).as_deref(), Some("beta\nrays"));
    let word = at(&view, cx, (8, 1));
    click(cx, word, 2);
    assert_eq!(copied(&view, cx).as_deref(), Some("rays"));
    click(cx, word, 3);
    assert_eq!(copied(&view, cx).as_deref(), Some("gamma rays"));
}

/// The columns drawn as selected, a row's worth to each range.
fn painted(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Vec<(u16, u16, u16)> {
    cx.run_until_parked();
    let (tint, geometry) = view.update(cx, |this, _| {
        let tint = gpui::Rgba::from(crate::shell::style::Tint {
            rgb: this.terminal_theme().primary(),
            ..crate::shell::style::tint::SELECTION
        });
        (tint, this.terminal.geometry)
    });
    cx.update(|window, _| {
        let scale = window.scale_factor();
        window
            .painted_quads()
            .iter()
            .filter(|quad| quad.background == tint.into())
            .map(|quad| {
                let bounds = quad.bounds.map(|value| value.0 / scale);
                let column = |x: f32| {
                    ((x - f32::from(geometry.grid.left())) / geometry.cell_width).round() as u16
                };
                let y = bounds.origin.y - f32::from(geometry.grid.top());
                (
                    (y / geometry.cell_height).round() as u16,
                    column(bounds.origin.x),
                    column(bounds.origin.x + bounds.size.width),
                )
            })
            .collect()
    })
}

#[gpui::test]
fn issue_1343_the_block_drawn_is_the_block_copied(cx: &mut TestAppContext) {
    let (view, cx, _wire) = showing(cx, "block-drawn", &TABLE);
    // Its last column holds the first half of a wide character on row 4.
    show(&view, cx, |surface| write(surface, (4, 4), "日 "));
    pull(&view, cx, (2, 3), (4, 5), OPTION);
    assert_eq!(painted(&view, cx), [(3, 2, 5), (4, 2, 6), (5, 2, 5)]);
    assert_eq!(copied(&view, cx).as_deref(), Some("one\ntw日\nsix"));
    // Option with another modifier drags out text, as without Option.
    pull(&view, cx, (2, 3), (4, 5), OPTION | Modifiers::shift());
    show(&view, cx, |surface| write(surface, (0, 9), "#"));
    pull(&view, cx, (2, 4), (4, 5), OPTION | Modifiers::function());
    let text = copied(&view, cx).unwrap_or_default();
    assert!(text.ends_with("\ne six"), "{text:?}");
}

#[gpui::test]
fn issue_1732_borders_brackets_and_sentence_marks_end_a_word(cx: &mut TestAppContext) {
    let line = "│name│ wait: stop! ok? say (yes) <tag>;x `cmd` ▌bar";
    let (view, cx, _wire) = showing(cx, "word-ends", &[(5, line)]);
    for word in [
        "name", "wait", "stop", "ok", "say", "yes", "tag", "x", "cmd", "bar",
    ] {
        let byte = line.find(word).unwrap_or_else(|| panic!("{word}"));
        let column = line[..byte].chars().count() as u16;
        let press = at(&view, cx, (column, 5));
        click(cx, press, 2);
        assert_eq!(copied(&view, cx).as_deref(), Some(word));
    }
}

/// The row above the screen is gone: the line is what is shown of it.
#[gpui::test]
fn issue_1221_a_line_cut_by_the_top_and_the_last_column(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, "cut-line");
    show(&view, cx, |surface| {
        blank(surface);
        two_panes(surface);
        write(surface, (0, 0), "0123456789012345678901234 word|");
        write(surface, (0, 1), "tail");
        write(surface, (31, 0), "beside");
    });
    let edge = at(&view, cx, (29, 0));
    click(cx, edge, 2);
    assert_eq!(range(&view, cx), Some(((26, 0), (29, 0), false)));
    click(cx, edge, 3);
    assert_eq!(range(&view, cx), Some(((0, 0), (3, 1), false)));
    // A blank line is its first cell, and never the next pane's.
    let empty = at(&view, cx, (9, 6));
    click(cx, empty, 3);
    assert_eq!(range(&view, cx), Some(((0, 6), (0, 6), false)));
}

#[gpui::test]
fn issue_2100_select_all_is_the_pressed_panes_and_outlives_the_others_output(
    cx: &mut TestAppContext,
) {
    let (view, cx, wire) = split(cx, "select-all-pane");
    show(&view, cx, |surface| {
        for (row, _) in TABLE {
            write(surface, (0, row), &" ".repeat(30));
        }
    });
    let seen = Seen::default();
    view.update(cx, |this, _| {
        assert_eq!(
            this.terminal
                .live
                .surface
                .as_ref()
                .map(|s| s.panes[0].pane_id.clone()),
            Some(PANE.into())
        );
        this.edit_menu.presenter = Box::new(Menu(seen.clone()));
    });
    let press = at(&view, cx, (40, 10));
    cx.simulate_mouse_down(press, MouseButton::Right, PLAIN);
    assert!(
        seen.borrow().is_some_and(|a| a.select_all),
        "only the focused pane is empty"
    );
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            let token = Some(MenuToken::Recorded(1));
            this.native_menu_action(EditAction::SelectAll, token, window, cx);
        })
    });
    assert_eq!(range(&view, cx), Some(((31, 0), (35, 5), false)));
    // The focused pane goes on printing.
    show(&view, cx, |surface| write(surface, (0, 4), "output"));
    let text = copied(&view, cx).unwrap_or_default();
    let rows: Vec<_> = text.lines().map(str::trim_end).collect();
    assert_eq!(rows, ["", "", "", "right", "right", "right"]);
    assert_eq!(received(&view, cx, &wire), []);
}

#[gpui::test]
fn issue_2100_select_all_after_a_block_is_all_the_text(cx: &mut TestAppContext) {
    let (view, cx, _wire) = showing(cx, "select-all-block", &[(0, "one two"), (1, "four")]);
    pull(&view, cx, (0, 0), (2, 1), OPTION);
    cx.update(|_, cx| view.update(cx, |this, cx| this.select_shown(cx)));
    let text = copied(&view, cx).unwrap_or_default();
    let rows: Vec<_> = text.lines().map(str::trim_end).collect();
    assert_eq!(rows, ["one two", "four"]);
}

/// A menu iPadOS did not show leaves Command-A to the program.
#[gpui::test]
fn issue_2100_no_menu_no_select_all(cx: &mut TestAppContext) {
    struct Refused(Seen);
    impl crate::edit_menu::MenuPresenter for Refused {
        fn publish(
            &mut self,
            _: gpui::AnyWindowHandle,
            availability: Option<crate::edit_menu::Availability>,
        ) {
            *self.0.borrow_mut() = availability;
        }
        fn present(&mut self, _: gpui::AnyWindowHandle, _: Point<Pixels>) -> Option<MenuToken> {
            None
        }
        fn dismiss(&mut self, _: gpui::AnyWindowHandle, _: MenuToken) {}
        fn revoked(&self, _: gpui::AnyWindowHandle, _: MenuToken) -> Option<String> {
            None
        }
    }
    let (view, cx, _wire) = showing(cx, "select-all-refused", &[(0, "one")]);
    let seen = Seen::default();
    view.update(cx, |this, _| {
        this.edit_menu.presenter = Box::new(Refused(seen.clone()));
    });
    let press = at(&view, cx, (20, 10));
    cx.simulate_mouse_down(press, MouseButton::Right, PLAIN);
    cx.update(|window, cx| view.update(cx, |this, _| this.publish_native_edits(window)));
    assert!(seen.borrow().is_some_and(|a| !a.select_all));
}
