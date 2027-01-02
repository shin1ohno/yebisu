//! Issue 1222: while a pane is drawn between rows, the selection's tint lies
//! on the selected cells where they are drawn, never on other text.
use super::*;
use crate::{handoff::Selection, shell::style::tint};
use gpui::{Background, Rgba};
use sheprd_client::protocol::{CellData, PaneSurfaceFrame};

const SELECTED: std::ops::Range<u16> = 0..5;

/// The frame's rows numbered, with `alpha beta` on row `alpha`.
fn rows(surface: &mut PaneSurfaceFrame, alpha: u16, offset: u64) {
    let width = usize::from(surface.frame.width);
    for (row, cells) in surface.frame.cells.chunks_mut(width).enumerate() {
        // Rows keep their text as they move down.
        let text = match row == usize::from(alpha) {
            true => "alpha beta".to_owned(),
            false => format!("line {}", row + 100 - usize::from(alpha)),
        };
        let mut text = text.chars();
        for cell in cells {
            *cell = CellData {
                symbol: text.next().unwrap_or(' ').to_string(),
                fg: 0,
                bg: 0,
                modifier: 0,
                skip: false,
                hyperlink: None,
            };
        }
    }
    surface.panes = single(|pane| {
        pane.scroll = Some(PaneSurfaceScrollMetrics {
            offset_from_bottom: offset,
            max_offset_from_bottom: 500,
            viewport_rows: 24,
        });
    });
}

fn show(view: &Entity<Smoke>, cx: &mut VisualTestContext, alpha: u16, offset: u64) {
    view.update(cx, |this, _| {
        let Some(shown) = this.terminal.live.surface.as_ref() else {
            panic!("surface");
        };
        let mut surface = (**shown).clone();
        rows(&mut surface, alpha, offset);
        let surface = Arc::new(surface);
        this.terminal.live.surface = Some(surface.clone());
        match this.terminal.link.inbox.lock() {
            Ok(mut live) => live.surface = Some(surface),
            Err(_) => panic!("inbox"),
        }
    });
}

/// A selection kept as a highlight while typing goes on: the wheel does not
/// scroll under one that still pauses typing.
fn select(view: &Entity<Smoke>, cx: &mut VisualTestContext, row: u16) {
    view.update(cx, |this, _| {
        this.sync_handoff();
        let Some(surface) = this.terminal.live.surface.as_ref() else {
            panic!("surface");
        };
        this.handoff.selection = Some(Selection {
            frame: Arc::new(surface.frame.clone()),
            anchor: (SELECTED.start, row),
            end: (SELECTED.end - 1, row),
            dragging: false,
        });
        this.handoff.passive_highlight = true;
    });
}

/// Draws a frame. Returns the rows the content is drawn below the grid, and
/// the (column, quarter row) points over which the tint is what shows.
fn drawn(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> (Option<f32>, Vec<(u16, u16)>) {
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    let g = view.read_with(cx, |this, _| this.terminal.geometry);
    let slide = view.read_with(cx, |this, _| this.terminal.presentation.offset());
    let selection: Background = Rgba::from(tint::SELECTION).into();
    let points = cx.update(|window, _| {
        let scale = window.scale_factor();
        let quads = window.painted_quads();
        (0..24 * 4)
            .flat_map(|quarter| (0..80).map(move |column| (column, quarter)))
            .filter(|&(column, quarter)| {
                let at = (g.grid.origin
                    + point(
                        px((f32::from(column) + 0.5) * g.cell_width),
                        px((f32::from(quarter) + 0.5) / 4. * g.cell_height),
                    ))
                .scale(scale);
                quads
                    .iter()
                    .rfind(|quad| {
                        quad.bounds.contains(&at) && quad.content_mask.bounds.contains(&at)
                    })
                    .is_some_and(|quad| quad.background == selection)
            })
            .collect()
    });
    (slide.map(|(_, offset)| offset), points)
}

/// The points over the selected cells of `row`, drawn `offset` rows lower.
fn over_cells(row: u16, offset: f32) -> Vec<(u16, u16)> {
    let top = f32::from(row) + offset;
    (0..24 * 4)
        .filter(|quarter| {
            let at = (f32::from(*quarter) + 0.5) / 4.;
            (top..top + 1.).contains(&at)
        })
        .flat_map(|quarter| SELECTED.map(move |column| (column, quarter)))
        .collect()
}

#[gpui::test]
fn issue_1222_the_selection_stays_on_its_text_while_the_rows_slide(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx);
    show(&view, cx, 5, 0);
    drawn(&view, cx);
    select(&view, cx, 5);
    assert_eq!(drawn(&view, cx).1, over_cells(5, 0.), "at rest");
    let at = over(&view, cx, FOCUSED);
    let row = cell_height(&view, cx);
    scroll(&view, cx, at, pixels(0., 0.75 * row), TouchPhase::Started);
    assert_eq!(drawn(&view, cx).1, over_cells(5, 0.), "before Herdr's rows");
    let slides = view.read_with(cx, |this, _| this.terminal.presentation.offset().is_some());
    assert!(slides, "the wheel did not start a slide");
    // Herdr's rows moved down by one, drawn part of a row above their place.
    show(&view, cx, 6, 1);
    let mut offset = None;
    for _ in 0..8 {
        let (now, tinted) = drawn(&view, cx);
        offset = now;
        assert!(
            tinted.is_empty() || Some(tinted.clone()) == now.map(|now| over_cells(6, now)),
            "{now:?}: the tint is over other text: {tinted:?}"
        );
        std::thread::sleep(Duration::from_millis(12));
    }
    // The spread is over: the pane rests a quarter row above the grid, where
    // a new selection is drawn with the text it covers.
    assert_eq!(offset, Some(-0.25));
    select(&view, cx, 6);
    assert_eq!(drawn(&view, cx).1, over_cells(6, -0.25), "between rows");
}
