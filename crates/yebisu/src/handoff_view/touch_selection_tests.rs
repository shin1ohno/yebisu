//! T1-T3, T9: raw `TouchEvent`s through GPUI's recognizer select a range
//! in Select mode, forward and backward, across rows and wide cells, and
//! copy exactly what is selected; Cancelled and Cancel never copy.
//!
//! Expected texts are written out from `mock_peer::surface`'s lines: line
//! `i` sits on frame row `i + 1` from column 1, so row 7 is "ANSI palette
//! and truecolour" (columns 1-27), row 8 is "Type here · keyboard and IME"
//! and row 2 is "日本語 ABC かな カナ 漢字" (日 at 1-2, 本 at 3-4, 語 at 5-6,
//! A at 8, B at 9, C at 10, か at 12-13).
use super::touch_selection_fixture::*;
use crate::{app::Smoke, core::Command};
use gpui::{
    ClipboardItem, Entity, TestAppContext, TouchDragEvent, TouchPhase, VisualTestContext, point, px,
};
use sheprd_client::protocol::ClientPaneInputEvent;

/// Rows 7 and 8 from (1, 7) to (4, 8): the rest of row 7 is blank cells.
fn rows_7_8(width: u16) -> String {
    format!(
        "ANSI palette and truecolour{}\n Type",
        " ".repeat(usize::from(width) - 28)
    )
}

fn width(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> u16 {
    view.read_with(cx, |this, _| {
        this.terminal
            .live
            .surface
            .as_ref()
            .map(|s| s.frame.width)
            .unwrap_or_else(|| panic!("surface"))
    })
}

/// T1: the range grows while the finger moves, before it lifts, forward
/// and backward across two rows; manual Copy writes exactly that text.
#[gpui::test]
fn a_finger_drag_selects_rows_forward_and_backward(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, "touch-t1");
    let expected = rows_7_8(width(&view, cx));
    for (from, to) in [((1, 7), (4, 8)), ((4, 8), (1, 7))] {
        select_on(&view, cx);
        let start = cell(&view, cx, from.0, from.1);
        let middle = cell(&view, cx, 3, 7);
        let finish = cell(&view, cx, to.0, to.1);
        touch(cx, 1, TouchPhase::Started, start);
        assert_eq!(
            range(&view, cx),
            Some((from, from, true)),
            "claimed at start"
        );
        touch(cx, 1, TouchPhase::Moved, middle);
        assert_eq!(
            range(&view, cx),
            Some((from, (3, 7), true)),
            "the range grows before the lift"
        );
        touch(cx, 1, TouchPhase::Moved, finish);
        assert_eq!(range(&view, cx), Some((from, to, true)));
        touch(cx, 1, TouchPhase::Ended, finish);
        assert_eq!(range(&view, cx), Some((from, to, false)));
        assert!(!owned(&view, cx));
        assert_eq!(selected(&view, cx).as_deref(), Some(expected.as_str()));
        let before = writes(&view, cx);
        view.update(cx, |this, cx| this.copy_selection(cx));
        assert_eq!(writes(&view, cx), before + 1);
        assert_eq!(clipboard(cx).as_deref(), Some(expected.as_str()));
        // Copy as One Line reads the same selection.
        let one_line = view.read_with(cx, |this, _| {
            let surface = this.terminal.live.surface.as_ref()?;
            this.handoff.selection.as_ref()?.surface_text(surface, true)
        });
        view.update(cx, |this, cx| this.copy_selection_as_one_line(cx));
        assert_eq!(clipboard(cx), one_line);
        view.update(cx, |this, _| this.end_selection());
    }
}

/// T2: the lift's own position is the end, with or without a Moved, and
/// a lift outside the terminal clamps to the row's edge. Copy on
/// selection copies once, on the lift only; later phases change nothing.
#[gpui::test]
fn the_lift_position_ends_the_range_and_copies_once(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, "touch-t2");
    view.update(cx, |this, _| this.handoff.copy_on_select = true);
    let w = width(&view, cx);
    let row_7 = format!(
        "ANSI palette and truecolour{}",
        " ".repeat(usize::from(w) - 28)
    );
    let outside = view.read_with(cx, |this, _| {
        let g = this.terminal.geometry;
        g.grid.origin + point(g.grid.size.width + px(40.), px(7.5 * g.cell_height))
    });
    let cases = [
        (
            "lift past the last move",
            vec![cell(&view, cx, 3, 7)],
            cell(&view, cx, 6, 7),
            "ANSI p".to_owned(),
        ),
        (
            "lift without a move",
            vec![],
            cell(&view, cx, 5, 7),
            "ANSI ".to_owned(),
        ),
        (
            "lift outside the terminal",
            vec![cell(&view, cx, 3, 7)],
            outside,
            row_7,
        ),
    ];
    for (name, moves, lift, text) in cases {
        select_on(&view, cx);
        let start = cell(&view, cx, 1, 7);
        cx.write_to_clipboard(ClipboardItem::new_string("sentinel".into()));
        let before = writes(&view, cx);
        ready(&view, cx);
        touch(cx, 2, TouchPhase::Started, start);
        for at in &moves {
            touch(cx, 2, TouchPhase::Moved, *at);
        }
        assert_eq!(writes(&view, cx), before, "{name}: copied before the lift");
        assert_eq!(clipboard(cx).as_deref(), Some("sentinel"), "{name}");
        touch(cx, 2, TouchPhase::Ended, lift);
        assert_eq!(
            selected(&view, cx).as_deref(),
            Some(text.as_str()),
            "{name}"
        );
        assert_eq!(writes(&view, cx), before + 1, "{name}: one copy");
        assert_eq!(clipboard(cx).as_deref(), Some(text.as_str()), "{name}");
        // Late phases of the finished contact are orphans.
        let late = cell(&view, cx, 20, 9);
        for phase in [TouchPhase::Moved, TouchPhase::Ended] {
            cx.update(|window, cx| {
                view.update(cx, |this, cx| {
                    let event = TouchDragEvent {
                        phase,
                        start_position: start,
                        position: late,
                    };
                    this.touch_selection(&event, gpui::DispatchPhase::Bubble, true, window, cx)
                })
            });
        }
        assert_eq!(
            selected(&view, cx).as_deref(),
            Some(text.as_str()),
            "{name}"
        );
        assert_eq!(writes(&view, cx), before + 1, "{name}: late phase copied");
        view.update(cx, |this, _| this.end_selection());
    }
}

type Interrupt = fn(&Entity<Smoke>, &mut VisualTestContext, gpui::Point<gpui::Pixels>);

/// T3: a Cancelled contact, Cancel and Select off in the middle of a drag
/// drop the range without copying; later phases cannot bring it back, and
/// the next contact selects again.
#[gpui::test]
fn cancelled_contacts_and_cancel_never_copy(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, "touch-t3");
    view.update(cx, |this, _| this.handoff.copy_on_select = true);
    let interrupts: [(&str, Interrupt); 3] = [
        ("Cancelled", |_, cx, at| {
            touch(cx, 3, TouchPhase::Cancelled, at)
        }),
        ("Cancel", |view, cx, _| {
            cx.update(|window, cx| view.update(cx, |this, cx| this.cancel_selection(window, cx)))
        }),
        ("Select off", |view, cx, _| {
            view.update(cx, |this, _| this.toggle_selection())
        }),
    ];
    for (name, interrupt) in interrupts {
        select_on(&view, cx);
        cx.write_to_clipboard(ClipboardItem::new_string("sentinel".into()));
        let before = writes(&view, cx);
        let start = cell(&view, cx, 1, 7);
        let grown = cell(&view, cx, 9, 8);
        ready(&view, cx);
        touch(cx, 3, TouchPhase::Started, start);
        touch(cx, 3, TouchPhase::Moved, grown);
        assert_eq!(range(&view, cx), Some(((1, 7), (9, 8), true)), "{name}");
        interrupt(&view, cx, grown);
        assert_eq!(range(&view, cx), None, "{name}: range kept");
        assert!(!owned(&view, cx), "{name}: still owned");
        let late = cell(&view, cx, 12, 8);
        touch(cx, 3, TouchPhase::Moved, late);
        touch(cx, 3, TouchPhase::Ended, late);
        assert_eq!(range(&view, cx), None, "{name}: late phase revived it");
        assert_eq!(writes(&view, cx), before, "{name}: copied");
        assert_eq!(clipboard(cx).as_deref(), Some("sentinel"), "{name}");
        // The next contact selects.
        if !view.read_with(cx, |this, _| this.handoff.select_mode) {
            select_on(&view, cx);
        }
        let lift = cell(&view, cx, 4, 7);
        drag(&view, cx, 4, start, &[lift]);
        assert_eq!(
            selected(&view, cx).as_deref(),
            Some("ANSI"),
            "{name}: retry"
        );
        assert_eq!(writes(&view, cx), before + 1, "{name}");
        view.update(cx, |this, _| this.end_selection());
    }
}

/// T9: wide cells widen either end to the whole glyph, in both
/// directions; Herdr 1 frames keep blank and empty spacers on one row.
#[gpui::test]
fn wide_cells_select_whole_glyphs_both_ways(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, "touch-t9");
    // (2, 2) is 日's spacer; (13, 2) is か's.
    for (from, to, text) in [
        ((2, 2), (9, 2), "日本語 AB"),
        ((9, 2), (2, 2), "日本語 AB"),
        ((13, 2), (8, 2), "ABC か"),
        ((4, 2), (4, 2), "本"),
    ] {
        select_on(&view, cx);
        let start = cell(&view, cx, from.0, from.1);
        let lift = cell(&view, cx, to.0, to.1);
        drag(&view, cx, 5, start, &[lift]);
        assert_eq!(
            selected(&view, cx).as_deref(),
            Some(text),
            "{from:?}..{to:?}"
        );
        view.update(cx, |this, _| this.end_selection());
    }
}

/// The window point at frame cell (`column`, `row`) in a split, through
/// the pane placement that draws it.
fn split_cell(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    column: u16,
    row: u16,
) -> gpui::Point<gpui::Pixels> {
    view.read_with(cx, |this, _| {
        let Some((_, surface)) = this.terminal.coherent_frame() else {
            panic!("coherent frame");
        };
        let g = this.terminal.geometry;
        let placements = g.framed_panes(&surface);
        let Some(placement) = placements
            .iter()
            .find(|p| crate::terminal::in_rect(p.pane.inner_rect, column, row))
        else {
            panic!("no pane draws ({column}, {row})");
        };
        placement.frame_origin
            + point(
                px((f32::from(column) + 0.5) * g.cell_width),
                px((f32::from(row) + 0.5) * g.cell_height),
            )
    })
}

/// T9: in a split, a drag into the other pane stops at its own pane's
/// edge, as a pointer drag does; with both densities.
#[gpui::test]
fn a_drag_stays_in_its_pane_in_both_densities(cx: &mut TestAppContext) {
    for compact in [false, true] {
        let (view, cx, _wire) = connected(cx, "touch-t9-split");
        view.update(cx, |this, cx| {
            this.terminal.compact = compact;
            cx.notify();
        });
        cx.run_until_parked();
        view.update(cx, |this, _| {
            let Some(shown) = this.terminal.live.surface.as_ref() else {
                panic!("surface");
            };
            let mut surface = (**shown).clone();
            let mut right = surface.panes[0].clone();
            surface.panes[0].rect.width = 40;
            surface.panes[0].inner_rect.width = 40;
            right.pane_id = "w1:p9".into();
            right.focused = false;
            right.rect.x = 41;
            right.rect.width = 39;
            right.inner_rect = right.rect;
            surface.panes.push(right);
            let surface = std::sync::Arc::new(surface);
            this.terminal.live.surface = Some(surface.clone());
            match this.terminal.link.inbox.lock() {
                Ok(mut live) => live.surface = Some(surface),
                Err(_) => panic!("inbox"),
            }
        });
        cx.run_until_parked();
        select_on(&view, cx);
        let start = split_cell(&view, cx, 5, 7);
        let path = [split_cell(&view, cx, 30, 7), split_cell(&view, cx, 60, 7)];
        drag(&view, cx, 6, start, &path);
        assert_eq!(
            range(&view, cx),
            Some(((5, 7), (39, 7), false)),
            "compact {compact}"
        );
        assert_eq!(
            selected(&view, cx).as_deref(),
            Some(format!(" palette and truecolour{}", " ".repeat(12)).as_str()),
            "compact {compact}"
        );
    }
}

/// T1, T9 on Herdr 2: the mock core echoes typed text into its emulator,
/// whose wide glyphs carry the Herdr 2 skip shape.
#[gpui::test]
fn a_finger_drag_selects_on_herdr2(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(gpui::size(px(1200.), px(1000.)));
    let (backend, _wire) =
        crate::core_mock::recorded(false).unwrap_or_else(|e| panic!("mock core: {e}"));
    view.update(cx, |this, cx| {
        this.shell
            .single_pane
            .set_mailbox(crate::shell::single_pane::Mailbox::detached());
        this.select_host("touch-herdr2");
        this.connect_core_using(cx, move |_| Ok(backend));
    });
    pump(&view, cx, |this| {
        this.terminal.live.connected && this.terminal.input.ready
    });
    let text = "abcdEFGH 日本語XY";
    view.update(cx, |this, _| {
        let destination =
            crate::terminal_input::destination(&this.terminal.live, this.terminal.link.generation)
                .unwrap_or_else(|| panic!("destination"));
        this.terminal
            .core
            .as_ref()
            .unwrap_or_else(|| panic!("core session"))
            .send(Command::Input(
                destination,
                ClientPaneInputEvent::TextCommit(text.into()),
            ))
            .unwrap_or_else(|e| panic!("command: {e}"));
    });
    let find = |this: &Smoke| -> Option<(u16, u16)> {
        let frame = &this.terminal.live.surface.as_ref()?.frame;
        let w = usize::from(frame.width);
        frame.cells.chunks(w).enumerate().find_map(|(row, cells)| {
            let col = cells.iter().position(|c| c.symbol == "a")?;
            let rest: String = cells[col..]
                .iter()
                .take(8)
                .map(|c| c.symbol.as_str())
                .collect();
            (rest == "abcdEFGH").then_some((col as u16, row as u16))
        })
    };
    pump(&view, cx, |this| find(this).is_some());
    let Some((col, row)) = view.read_with(cx, |this, _| find(this)) else {
        panic!("echo");
    };
    // "abcdEFGH 日本語XY": 日 at col + 9, its skip cell at col + 10, Y at col + 16.
    let skip = view.read_with(cx, |this, _| {
        this.terminal.live.surface.as_ref().is_some_and(|s| {
            let f = &s.frame;
            f.cells[usize::from(row) * usize::from(f.width) + usize::from(col) + 10].skip
        })
    });
    assert!(skip, "Herdr 2 marks 日's second cell skip");
    for (from, to, expected) in [(col, col + 7, "abcdEFGH"), (col + 16, col + 10, "日本語XY")] {
        view.update(cx, |this, _| {
            this.refresh_terminal_input();
            this.toggle_selection();
        });
        cx.run_until_parked();
        view.update(cx, |this, _| this.refresh_terminal_input());
        let start = cell(&view, cx, from, row);
        touch(cx, 7, TouchPhase::Started, start);
        let lift = cell(&view, cx, to, row);
        touch(cx, 7, TouchPhase::Moved, lift);
        touch(cx, 7, TouchPhase::Ended, lift);
        assert_eq!(selected(&view, cx).as_deref(), Some(expected));
        view.update(cx, |this, cx| this.copy_selection(cx));
        assert_eq!(clipboard(cx).as_deref(), Some(expected));
        view.update(cx, |this, _| this.end_selection());
    }
}

/// #943: with After copying: Clear, a lift copies once and the selection
/// goes, so the next key types; with Keep, the default, it stays. The mouse
/// and the finger end a selection the same way.
#[gpui::test]
fn issue_943_a_copied_selection_goes_and_typing_works_at_once(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, "touch-943");
    let start = cell(&view, cx, 1, 7);
    let lift = cell(&view, cx, 6, 7);
    for (clear, pointer) in [(false, false), (true, false), (true, true)] {
        view.update(cx, |this, _| {
            this.end_selection();
            this.handoff.copy_on_select = true;
            this.handoff.clear_after_copy = clear;
        });
        cx.write_to_clipboard(ClipboardItem::new_string("sentinel".into()));
        ready(&view, cx);
        let before = writes(&view, cx);
        if pointer {
            cx.simulate_mouse_down(start, gpui::MouseButton::Left, Default::default());
            cx.simulate_mouse_move(lift, gpui::MouseButton::Left, Default::default());
            cx.simulate_mouse_up(lift, gpui::MouseButton::Left, Default::default());
        } else {
            select_on(&view, cx);
            drag(&view, cx, 6, start, &[lift]);
        }
        let case = format!("clear {clear}, pointer {pointer}");
        assert_eq!(clipboard(cx).as_deref(), Some("ANSI p"), "{case}");
        assert_eq!(writes(&view, cx), before + 1, "{case}: one copy");
        view.read_with(cx, |this, _| {
            assert_eq!(this.handoff.selection.is_none(), clear, "{case}");
            assert_eq!(this.handoff.blocks_input(), !clear, "{case}");
        });
    }
}

/// #943: the one cell a plain tap leaves highlighted is not copied, and with
/// Clear it goes, as every selection does.
#[gpui::test]
fn issue_943_a_plain_tap_leaves_nothing_highlighted(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, "touch-943-tap");
    let at = cell(&view, cx, 1, 7);
    for clear in [false, true] {
        view.update(cx, |this, _| {
            this.end_selection();
            this.handoff.drag_select = true;
            this.handoff.copy_on_select = true;
            this.handoff.clear_after_copy = clear;
        });
        cx.write_to_clipboard(ClipboardItem::new_string("sentinel".into()));
        ready(&view, cx);
        cx.simulate_click(at, Default::default());
        assert_eq!(clipboard(cx).as_deref(), Some("sentinel"), "{clear}");
        view.read_with(cx, |this, _| {
            assert_eq!(this.handoff.selection.is_none(), clear, "{clear}");
            assert!(!this.handoff.blocks_input(), "{clear}");
        });
    }
}

/// #943 with an Option + drag: a block is copied and goes, whatever stands
/// beside it in the rows it crosses.
#[gpui::test]
fn issue_943_a_copied_block_goes_too(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, "touch-943-block");
    let (start, end) = (cell(&view, cx, 1, 7), cell(&view, cx, 4, 8));
    view.update(cx, |this, _| {
        this.handoff.copy_on_select = true;
        this.handoff.clear_after_copy = true;
        let Some(shown) = this.terminal.live.surface.as_ref() else {
            panic!("no surface");
        };
        // More than the 2 MiB a copy takes, to the right of the block.
        let mut surface = (**shown).clone();
        let at = usize::from(surface.frame.width) * 7 + 20;
        surface.frame.cells[at].symbol = "x".repeat(crate::handoff::TEXT_LIMIT + 1);
        let surface = Some(std::sync::Arc::new(surface));
        this.terminal.live.surface = surface.clone();
        match this.terminal.link.inbox.lock() {
            Ok(mut live) => live.surface = surface,
            Err(_) => panic!("inbox"),
        }
    });
    ready(&view, cx);
    let before = writes(&view, cx);
    let option = gpui::Modifiers::alt();
    cx.simulate_mouse_down(start, gpui::MouseButton::Left, option);
    cx.simulate_mouse_move(end, gpui::MouseButton::Left, option);
    cx.simulate_mouse_up(end, gpui::MouseButton::Left, option);
    assert_eq!(writes(&view, cx), before + 1, "one copy");
    let text = clipboard(cx).unwrap_or_default();
    assert!(text.starts_with("ANSI\n") && text.len() < 12, "{text:?}");
    assert_eq!(range(&view, cx), None, "the block stayed");
}

/// #943: a selection too long to copy is not thrown away as if it had been.
#[gpui::test]
fn issue_943_a_selection_that_was_not_copied_stays(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, "touch-943-long");
    let start = cell(&view, cx, 1, 7);
    let lift = cell(&view, cx, 6, 7);
    view.update(cx, |this, _| {
        this.handoff.copy_on_select = true;
        this.handoff.clear_after_copy = true;
    });
    select_on(&view, cx);
    let before = writes(&view, cx);
    touch(cx, 7, TouchPhase::Started, start);
    touch(cx, 7, TouchPhase::Moved, lift);
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            // More than the 2 MiB a copy takes, on the selected row.
            let Some(shown) = this.terminal.live.surface.as_ref() else {
                panic!("no surface");
            };
            let mut surface = (**shown).clone();
            let at = usize::from(surface.frame.width) * 7 + 2;
            surface.frame.cells[at].symbol = "x".repeat(crate::handoff::TEXT_LIMIT + 1);
            let Some(selection) = this.handoff.selection.as_mut() else {
                panic!("no selection");
            };
            selection.frame = std::sync::Arc::new(surface.frame.clone());
            this.terminal.live.surface = Some(std::sync::Arc::new(surface));
            this.handoff.touch_owner = None;
            this.copy_on_lift(window, cx);
            assert!(this.handoff.selection.is_some(), "the selection went");
        });
    });
    assert_eq!(writes(&view, cx), before, "nothing was copied");
}

/// #1274: Command-C copies and leaves the highlight; the next key ends it.
#[gpui::test]
fn issue_1274_command_c_keeps_the_selection(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, "touch-1274");
    let start = cell(&view, cx, 1, 2);
    let end = cell(&view, cx, 6, 2);
    cx.simulate_mouse_down(start, gpui::MouseButton::Left, Default::default());
    cx.simulate_mouse_move(end, gpui::MouseButton::Left, Default::default());
    cx.simulate_mouse_up(end, gpui::MouseButton::Left, Default::default());
    let made = Some(((1, 2), (6, 2), false));
    assert_eq!(range(&view, cx), made);
    let before = writes(&view, cx);
    cx.simulate_keystrokes("cmd-c");
    assert_eq!(writes(&view, cx), before + 1, "one copy");
    assert_eq!(clipboard(cx).as_deref(), Some("日本語"));
    assert_eq!(range(&view, cx), made, "the copy took the highlight away");
    cx.simulate_keystrokes("ctrl-a");
    assert_eq!(range(&view, cx), None, "a new key ends it");
}

/// #903 with a mouse, across a horizontal divider: the drag goes on below its
/// pane, and the range ends on the pane's last row.
#[gpui::test]
fn issue_903_a_mouse_drag_stays_above_a_horizontal_divider(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, "mouse-903-split");
    view.update(cx, |this, cx| {
        let Some(shown) = this.terminal.live.surface.as_ref() else {
            panic!("surface");
        };
        let mut surface = (**shown).clone();
        let mut below = surface.panes[0].clone();
        surface.panes[0].rect.height = 9;
        surface.panes[0].inner_rect.height = 9;
        below.pane_id = "w1:p9".into();
        below.focused = false;
        below.rect.y = 10;
        below.rect.height -= 10;
        below.inner_rect = below.rect;
        surface.panes.push(below);
        let surface = std::sync::Arc::new(surface);
        this.terminal.live.surface = Some(surface.clone());
        match this.terminal.link.inbox.lock() {
            Ok(mut live) => live.surface = Some(surface),
            Err(_) => panic!("inbox"),
        }
        cx.notify();
    });
    cx.run_until_parked();
    ready(&view, cx);
    let start = split_cell(&view, cx, 5, 7);
    let beyond = split_cell(&view, cx, 12, 14);
    cx.simulate_mouse_down(start, gpui::MouseButton::Left, Default::default());
    cx.simulate_mouse_move(beyond, gpui::MouseButton::Left, Default::default());
    assert_eq!(range(&view, cx), Some(((5, 7), (12, 8), true)));
    cx.simulate_mouse_up(beyond, gpui::MouseButton::Left, Default::default());
    assert_eq!(range(&view, cx), Some(((5, 7), (12, 8), false)));
    let text = selected(&view, cx).unwrap_or_default();
    assert_eq!(text.lines().count(), 2, "{text:?}");
}

/// #454: Copy: On selection also copies in a pane whose program takes the
/// mouse, once, when the finger lifts.
#[gpui::test]
fn issue_454_a_selection_is_copied_in_a_pane_that_takes_the_mouse(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, "touch-454");
    view.update(cx, |this, _| {
        this.handoff.copy_on_select = true;
        let Some(shown) = this.terminal.live.surface.as_ref() else {
            panic!("surface");
        };
        let mut surface = (**shown).clone();
        surface.panes[0].mouse_reporting = true;
        let surface = Some(std::sync::Arc::new(surface));
        this.terminal.live.surface = surface.clone();
        match this.terminal.link.inbox.lock() {
            Ok(mut live) => live.surface = surface,
            Err(_) => panic!("inbox"),
        }
    });
    select_on(&view, cx);
    let start = cell(&view, cx, 1, 7);
    let lift = cell(&view, cx, 6, 7);
    cx.write_to_clipboard(ClipboardItem::new_string("sentinel".into()));
    let before = writes(&view, cx);
    ready(&view, cx);
    touch(cx, 9, TouchPhase::Started, start);
    touch(cx, 9, TouchPhase::Moved, lift);
    assert_eq!(
        clipboard(cx).as_deref(),
        Some("sentinel"),
        "before the lift"
    );
    touch(cx, 9, TouchPhase::Ended, lift);
    assert_eq!(clipboard(cx).as_deref(), Some("ANSI p"));
    assert_eq!(writes(&view, cx), before + 1, "one copy");
}
