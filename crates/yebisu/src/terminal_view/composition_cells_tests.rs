//! Where an uncommitted composition, its caret and the text after the cursor
//! are drawn: painter geometry first, then a window that UIKit's callbacks
//! mark text in. What an IME sends is only seen on an iPad.
use super::*;
use crate::{
    app::Smoke,
    handoff_view::touch_selection_fixture::{connected, ready},
};
use gpui::{
    Empty, Entity, EntityInputHandler, Quad, TestAppContext, VisualTestContext, canvas, font,
    prelude::*,
};
use sheprd_client::protocol::CursorState;
use std::{cell::Cell, rc::Rc, sync::Arc};

const CELL_HEIGHT: f32 = 20.;

/// Runs `check` while an 800 x 600 canvas paints, with a painter that knows
/// its cell width and the cursor at column 4 of row 1.
fn painting(
    cx: &mut VisualTestContext,
    check: impl FnOnce(&mut TerminalPainter, f32, Bounds<Pixels>, Bounds<Pixels>, &mut Window) + 'static,
) {
    let ran = Rc::new(Cell::new(false));
    let done = ran.clone();
    cx.draw(Point::default(), size(px(800.), px(600.)), |_, _| {
        canvas(
            |_, _, _| (),
            move |grid, _, window, cx| {
                let mut painter = TerminalPainter::default();
                let width = painter.cell_width(&font("Menlo"), window, cx);
                let cursor = Bounds::new(
                    grid.origin + point(px(width * 4.), px(CELL_HEIGHT)),
                    size(px(width), px(CELL_HEIGHT)),
                );
                check(&mut painter, width, cursor, grid, window);
                done.set(true);
            },
        )
        .size_full()
    });
    assert!(ran.get(), "nothing was painted");
}

/// The cells `text` has while composing: each character's left edge and
/// width in cells, and the character under the middle of each.
fn assert_cells(cx: &mut TestAppContext, text: &'static str, expected: &'static [(usize, usize)]) {
    let (_, cx) = cx.add_window_view(|_, _| Empty);
    painting(cx, move |painter, width, cursor, grid, window| {
        let near = |a: Pixels, b: f32| (f32::from(a) - b).abs() < 0.01;
        let left = f32::from(cursor.left());
        let mut utf16 = 0;
        for (character, &(at, cells)) in text.chars().zip(expected) {
            let range = utf16..utf16 + character.len_utf16();
            let bounds = painter.composition_bounds(
                text,
                range.clone(),
                cursor,
                grid,
                &font("Menlo"),
                window,
            );
            assert!(
                near(bounds.left(), left + at as f32 * width)
                    && near(bounds.size.width, cells as f32 * width),
                "{character}: {bounds:?}, cell {width}"
            );
            let hit = bounds.origin + point(px(cells as f32 * width / 4.), px(1.));
            assert_eq!(
                painter.composition_index(text, hit, cursor, grid, &font("Menlo"), window),
                Some(range.start),
                "{character}: hit"
            );
            utf16 = range.end;
        }
        let total: usize = expected.iter().map(|(_, cells)| cells).sum();
        let end =
            painter.composition_bounds(text, utf16..utf16, cursor, grid, &font("Menlo"), window);
        assert!(near(end.left(), left + total as f32 * width), "{end:?}");
        painter.paint_composition(text, cursor.origin, grid, &font("Menlo"), window);
    });
    // The ground the composition is painted on is as wide.
    let total: usize = expected.iter().map(|(_, cells)| cells).sum();
    cx.update(|window, cx| {
        let width = TerminalPainter::default().cell_width(&font("Menlo"), window, cx);
        let scale = window.scale_factor();
        let painted = window
            .painted_quads()
            .iter()
            .map(|quad| quad.bounds.size.width.0 / scale)
            .fold(0., f32::max);
        assert!((painted - total as f32 * width).abs() < 1., "{painted}");
    });
}

#[gpui::test]
fn issue_1140_composing_text_takes_the_cells_it_will_have(cx: &mut TestAppContext) {
    assert_cells(cx, "注音a", &[(0, 2), (2, 2), (4, 1)]);
}

#[gpui::test]
fn issue_275_a_commit_does_not_move_japanese_text(cx: &mut TestAppContext) {
    assert_cells(cx, "おはよう", &[(0, 2), (2, 2), (4, 2), (6, 2)]);
}

#[test]
fn a_character_keeps_what_combines_with_it() {
    let cut = |text: &'static str| -> Vec<&str> {
        clusters(text)
            .into_iter()
            .map(|range| &text[range])
            .collect()
    };
    assert_eq!(cut("か\u{3099}な"), ["か\u{3099}", "な"]);
    assert_eq!(cut("👍🏽a"), ["👍🏽", "a"]);
    assert_eq!(cut("👩\u{200d}💻x"), ["👩\u{200d}💻", "x"]);
    assert_eq!(cut("🇯🇵🇺🇸"), ["🇯🇵", "🇺🇸"]);
    assert_eq!(cut(""), Vec::<&str>::new());
}

fn row(text: &str) -> Vec<CellData> {
    text.chars()
        .flat_map(|c| {
            let wide = c.width() == Some(2);
            std::iter::once(c.to_string()).chain(wide.then(|| " ".to_owned()))
        })
        .map(|symbol| CellData {
            symbol,
            fg: 0,
            bg: 0,
            modifier: 0,
            skip: false,
            hyperlink: None,
        })
        .collect()
}

/// The text moved aside, as shown.
fn moved(text: &str, room: usize) -> Option<String> {
    pushed(&row(text), room).map(|frame| frame.cells.iter().map(|c| c.symbol.as_str()).collect())
}

#[test]
fn text_after_the_cursor_moves_up_to_a_gap_that_can_take_it() {
    assert_eq!(moved("Herdr is     |", 4).as_deref(), Some("Herdr is"));
    // A gap must keep a blank, or two words would touch.
    assert_eq!(moved("Herdr    |", 4).as_deref(), Some("Herdr    |"));
    assert_eq!(moved("日本  x", 1).as_deref(), Some("日 本 "));
    assert_eq!(moved("       |", 4), None, "nothing at the cursor");
    assert_eq!(moved("", 4), None);
}

const TEXT: u32 = 0x02_11_22_33;

/// Shows `Herdr` on its own ground from the cursor at (4, 1), and a frame's
/// edge at column 30.
fn herdr_at_the_cursor(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    view.update(cx, |this, cx| {
        let Some(shown) = this.terminal.live.surface.as_ref() else {
            panic!("surface");
        };
        let mut surface = (**shown).clone();
        let width = usize::from(surface.frame.width);
        for (cell, new) in surface.frame.cells[width..2 * width]
            .iter_mut()
            .zip(row(&format!("{:<4}{:<26}|{:<49}", "", "Herdr", "")))
        {
            *cell = new;
        }
        for cell in &mut surface.frame.cells[width + 4..width + 9] {
            cell.bg = TEXT;
        }
        surface.frame.cursor = Some(CursorState {
            x: 4,
            y: 1,
            visible: true,
            shape: 1,
        });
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

fn mark(view: &Entity<Smoke>, cx: &mut VisualTestContext, text: &str, selected: Range<usize>) {
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.terminal_focus.focus(window, cx);
            this.refresh_terminal_input();
            this.replace_and_mark_text_in_range(None, text, Some(selected), window, cx);
            assert_eq!(this.terminal.input.composition.text, text);
            cx.notify();
        })
    });
    cx.run_until_parked();
}

/// The quads of `color` in the drawn frame, in window points.
fn quads(cx: &mut VisualTestContext, color: u32) -> Vec<Bounds<f32>> {
    cx.update(|window, _| {
        let scale = window.scale_factor();
        window
            .painted_quads()
            .iter()
            .filter(|quad: &&Quad| quad.background == rgb(color).into())
            .map(|quad| quad.bounds.map(|value| value.0 / scale))
            .collect()
    })
}

/// The caret drawn and where the IME is told the caret is.
fn caret(view: &Entity<Smoke>, cx: &mut VisualTestContext, at: usize) -> f32 {
    let color = view.update(cx, |this, _| this.terminal_theme().cursor);
    let told = cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.bounds_for_range(at..at, Bounds::default(), window, cx)
                .unwrap_or_else(|| panic!("no bounds"))
        })
    });
    let drawn: Vec<_> = quads(cx, color)
        .into_iter()
        .filter(|quad| (quad.size.width - 2.).abs() < 0.6)
        .collect();
    let [drawn] = drawn.as_slice() else {
        panic!("one caret expected: {drawn:?}")
    };
    assert!((drawn.origin.x - f32::from(told.left())).abs() < 1.);
    assert!((drawn.origin.y - f32::from(told.top())).abs() < 1.);
    assert!((drawn.size.height - f32::from(told.size.height)).abs() < 1.);
    drawn.origin.x
}

#[gpui::test]
fn issue_700_the_caret_shows_in_the_composition_and_moves(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, "composing-caret");
    herdr_at_the_cursor(&view, cx);
    mark(&view, cx, "打字", 2..2);
    let end = caret(&view, cx, 2);
    mark(&view, cx, "打字", 1..1);
    let middle = caret(&view, cx, 1);
    let cell = view.read_with(cx, |this, _| this.terminal.geometry.cell_width);
    assert!((end - middle - 2. * cell).abs() < 1., "{middle} to {end}");
}

#[gpui::test]
fn issue_700_the_text_after_the_cursor_moves_aside(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, "composing-tail");
    herdr_at_the_cursor(&view, cx);
    let g = view.read_with(cx, |this, _| this.terminal.geometry);
    let column = |at: f32| f32::from(g.grid.left()) + at * g.cell_width;
    let herdr = |cx: &mut VisualTestContext| {
        let shown = quads(cx, TEXT & 0xff_ff_ff);
        shown
            .iter()
            .map(|quad| (quad.origin.x, quad.origin.x + quad.size.width))
            .collect::<Vec<_>>()
    };
    let near = |(left, right): (f32, f32), from: f32| {
        (left - column(from)).abs() < 1. && (right - column(from + 5.)).abs() < 1.
    };
    let before = herdr(cx);
    assert!(before.iter().all(|&at| near(at, 4.)), "{before:?}");
    mark(&view, cx, "打字", 2..2);
    // The same ground again four cells to the right, over the old one.
    let after = herdr(cx);
    assert!(after.last().is_some_and(|&at| near(at, 8.)), "{after:?}");
    // The commit's echo has not come yet: the row is as the host drew it.
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.replace_text_in_range(None, "打字", window, cx);
        })
    });
    cx.run_until_parked();
    assert!(herdr(cx).iter().all(|&at| near(at, 4.)));
}
