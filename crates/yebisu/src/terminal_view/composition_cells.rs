//! An uncommitted composition on the terminal's cells. Each character takes
//! the cells it will have once committed, so a commit moves nothing, and the
//! painting, the IME's candidate bounds and hit testing share one layout.
//! What stands after the cursor moves aside for the text being composed, as
//! in any text field, instead of disappearing under it.
use super::fit::{Fitted, Ink};
use super::{Ground, TerminalPainter, byte_index, composition, composition_origin};
use crate::{handoff::cells::continuations, input::Input};
use gpui::{
    App, Bounds, ContentMask, Font, Pixels, Point, ShapedLine, Size, Window, fill, point, px, rgb,
    size,
};
use sheprd_client::protocol::{CellData, FrameData, PaneSurfaceFrame};
use std::ops::Range;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

const CARET_WIDTH: Pixels = px(2.);
const CLAUSE_LINE: Pixels = px(2.);

/// One character with what combines with it.
struct Cluster {
    /// Its first byte in the text.
    start: usize,
    x: Pixels,
    width: Pixels,
    line: ShapedLine,
}

/// A composition laid out for drawing.
pub(super) struct Composed {
    clusters: Vec<Cluster>,
    len: usize,
    pub(super) width: Pixels,
    /// The cell the clusters stand on; a text field's text is one line.
    cell: Option<Size<Pixels>>,
    /// The byte the IME works at, kept in view when the text is wider than
    /// its pane; without one the end is.
    active: Option<usize>,
}

impl Composed {
    /// The left edge of the character at byte `index`, or the text's end.
    fn x_for_index(&self, index: usize) -> Pixels {
        let Some(cluster) = self
            .clusters
            .iter()
            .rfind(|cluster| cluster.start <= index)
            .filter(|_| index < self.len)
        else {
            return self.width;
        };
        if self.cell.is_none() {
            return cluster.line.x_for_index(index);
        }
        if index == cluster.start {
            cluster.x
        } else {
            cluster.x + cluster.width
        }
    }

    /// The byte index of the character edge nearest to `x`.
    fn closest_index_for_x(&self, x: Pixels) -> usize {
        if let ([whole], false) = (self.clusters.as_slice(), self.cell.is_some()) {
            return whole.line.closest_index_for_x(x);
        }
        self.clusters
            .iter()
            .find(|cluster| x < cluster.x + cluster.width / 2.)
            .map_or(self.len, |cluster| cluster.start)
    }

    /// Where the text starts: at the cursor, moved back by whole cells only
    /// as far as it takes to stay inside `grid`.
    fn origin(&self, cursor: Point<Pixels>, grid: Bounds<Pixels>) -> Point<Pixels> {
        let Some(cell) = self.cell else {
            return composition_origin(cursor, self.width, grid);
        };
        let back = |past: Pixels, cell: Pixels| cell * (past / cell - 0.01).ceil().max(0.);
        let mut x = cursor.x - back(cursor.x + self.width - grid.right(), cell.width);
        if let Some(active) = self.active
            && x < grid.left()
        {
            x = x.max(grid.left() - self.x_for_index(active));
        }
        let y = cursor.y - back(cursor.y + cell.height - grid.bottom(), cell.height);
        point(x, y)
    }

    /// The bounds of `range` (UTF-16) where it is drawn, cut to `grid`. A
    /// caret, or a range out of view, is a cell wide where there is room.
    pub(super) fn bounds(
        &self,
        text: &str,
        range: Range<usize>,
        cursor: Bounds<Pixels>,
        grid: Bounds<Pixels>,
    ) -> Bounds<Pixels> {
        let origin = self.origin(cursor.origin, grid);
        let start = origin.x + self.x_for_index(byte_index(text, range.start));
        let end = origin.x + self.x_for_index(byte_index(text, range.end));
        let (x, width) = if self.cell.is_some() {
            let x = start.min(grid.right() - CARET_WIDTH).max(grid.left());
            let end = end.min(grid.right());
            let caret = cursor.size.width.min(grid.right() - x);
            (x, if end > x { end - x } else { caret })
        } else {
            let width = (end - start).max(cursor.size.width);
            (start.min(grid.right() - width).max(grid.left()), width)
        };
        Bounds::new(point(x, origin.y), size(width, cursor.size.height))
    }

    /// The UTF-16 index drawn nearest to `at`, if it is on the text's row.
    pub(super) fn index(
        &self,
        text: &str,
        at: Point<Pixels>,
        cursor: Bounds<Pixels>,
        grid: Bounds<Pixels>,
    ) -> Option<usize> {
        let origin = self.origin(cursor.origin, grid);
        if at.y < origin.y || at.y >= origin.y + cursor.size.height {
            return None;
        }
        let index = self.closest_index_for_x(at.x - origin.x);
        Some(text[..index].encode_utf16().count())
    }

    /// Paints the text over the cells it covers. A layer of its own, painted
    /// after the frame, keeps it above the cells and the cursor. It clips to
    /// `grid`, so text wider than a popup never paints over the pane beneath.
    pub(super) fn paint(
        &self,
        painter: &TerminalPainter,
        cursor: Point<Pixels>,
        grid: Bounds<Pixels>,
        window: &mut Window,
    ) {
        let origin = self.origin(cursor, grid);
        let height = px(painter.cell_height);
        let bounds = Bounds::new(origin, size(self.width, height));
        let color = rgb(painter.theme.foreground);
        window.with_content_mask(Some(ContentMask { bounds: grid }), |window| {
            window.paint_layer(bounds, |window| {
                window.paint_quad(fill(bounds, rgb(painter.theme.background)));
                window.paint_quad(fill(
                    Bounds::new(
                        origin + point(px(0.), height - px(2.)),
                        size(self.width, px(1.)),
                    ),
                    color,
                ));
                let painted = self.clusters.iter().try_for_each(|cluster| {
                    let at = origin + point(cluster.x, px(0.));
                    #[cfg(test)]
                    window_tests::note(at, cluster.width);
                    let line = &cluster.line;
                    // On the baseline of the cells beside it.
                    let metrics = painter.line_metrics.unwrap_or((line.ascent, line.descent));
                    let ink = Ink::advance(line);
                    Fitted::new(line, ink, at, cluster.width, height, metrics)
                        .paint(line, color, window)
                });
                if painted.is_err() {
                    tracing::warn!(category = "glyph_paint", "IME composition paint failed");
                }
            });
        });
    }
}

/// `text` cut before each character that takes cells of its own: combining
/// marks, joined emoji, skin tones and the second half of a flag stay with
/// the character before them.
fn clusters(text: &str) -> Vec<Range<usize>> {
    let regional = |c: char| ('\u{1f1e6}'..='\u{1f1ff}').contains(&c);
    let mut found: Vec<Range<usize>> = Vec::new();
    for (at, c) in text.char_indices() {
        let end = at + c.len_utf8();
        if let Some(last) = found.last_mut() {
            let before = &text[last.clone()];
            let half_flag = regional(c) && before.chars().filter(|&c| regional(c)).count() == 1;
            if c.width() == Some(0)
                || before.ends_with('\u{200d}')
                || half_flag
                || text[last.start..end].width() <= before.width()
            {
                last.end = end;
                continue;
            }
        }
        found.push(at..end);
    }
    found
}

/// The part of the row from the cursor on that makes room for a composition
/// `room` cells wide: up to the first gap that can give up that many blanks,
/// so a frame or a second column further right stays in place, else up to the
/// pane's edge. `None` when nothing stands there.
fn pushed(row: &[CellData], room: usize) -> Option<FrameData> {
    let continuing = continuations(row);
    let blank = |(cell, &continues): (&CellData, &bool)| {
        !continues && cell.symbol.chars().all(char::is_whitespace)
    };
    let blanks: Vec<bool> = row.iter().zip(&continuing).map(blank).collect();
    let end = blanks
        .windows(room + 1)
        .position(|gap| !gap.contains(&false))
        .unwrap_or(row.len());
    if !blanks[..end].contains(&false) {
        return None;
    }
    Some(FrameData {
        width: u16::try_from(end).ok()?,
        height: 1,
        cells: row[..end].to_vec(),
        cursor: None,
        hyperlinks: Vec::new(),
        graphics: Vec::new(),
    })
}

/// The cells from the input cursor to its pane's right edge.
fn after_cursor(surface: &PaneSurfaceFrame) -> Option<&[CellData]> {
    let popup = surface.popup.as_ref();
    let frame = popup.map_or(&surface.frame, |popup| &popup.frame);
    let cursor = frame.cursor.as_ref()?;
    let end = surface
        .panes
        .iter()
        .filter(|_| popup.is_none())
        .map(|pane| pane.inner_rect)
        .find(|rect| crate::terminal::in_rect(*rect, cursor.x, cursor.y))
        .map_or(frame.width, |rect| rect.x.saturating_add(rect.width))
        .min(frame.width);
    let row = usize::from(cursor.y) * usize::from(frame.width);
    frame
        .cells
        .get(row + usize::from(cursor.x)..row + usize::from(end))
}

impl TerminalPainter {
    /// Lays `text` out on the terminal's cells. A painter that never measured
    /// a cell draws a text field, whose text is one line of the font's own
    /// widths, committed or not.
    pub(super) fn compose(&self, text: &str, font: &Font, window: &Window) -> Composed {
        let drawn = composition::drawn(text);
        let Some(cell_width) = self.drawn_cell_width() else {
            let line = self.shape(font, 0, &drawn, window);
            return Composed {
                len: text.len(),
                width: line.width,
                cell: None,
                active: None,
                clusters: vec![Cluster {
                    start: 0,
                    x: px(0.),
                    width: line.width,
                    line,
                }],
            };
        };
        let mut cells = 0;
        let clusters = clusters(&drawn)
            .into_iter()
            .map(|range| {
                let symbol = &drawn[range.clone()];
                let span = symbol.width().max(1);
                let x = px(cells as f32 * cell_width);
                cells += span;
                Cluster {
                    start: range.start,
                    x,
                    width: px(span as f32 * cell_width),
                    line: self.shape(font, 0, symbol, window),
                }
            })
            .collect();
        Composed {
            clusters,
            len: text.len(),
            width: px(cells as f32 * cell_width),
            cell: Some(size(px(cell_width), px(self.cell_height))),
            active: None,
        }
    }

    /// `compose` for the terminal's composition, which keeps the clause being
    /// converted, or the caret, in view.
    fn compose_input(&self, input: &Input, font: &Font, window: &Window) -> Composed {
        Composed {
            active: Some(input.byte(input.selected.start)),
            ..self.compose(&input.text, font, window)
        }
    }

    /// The bounds of `range` (UTF-16) of the composition painted by
    /// `paint_input_composition`, for the IME; the cursor without one.
    pub(crate) fn input_bounds(
        &self,
        input: &Input,
        range: Range<usize>,
        cursor: Bounds<Pixels>,
        area: Bounds<Pixels>,
        font: &Font,
        window: &Window,
    ) -> Bounds<Pixels> {
        if input.text.is_empty() {
            return cursor;
        }
        self.compose_input(input, font, window)
            .bounds(&input.text, range, cursor, area)
    }

    /// The UTF-16 index of the composition drawn at `at`.
    pub(crate) fn input_index(
        &self,
        input: &Input,
        at: Point<Pixels>,
        cursor: Bounds<Pixels>,
        area: Bounds<Pixels>,
        font: &Font,
        window: &Window,
    ) -> Option<usize> {
        if input.text.is_empty() || !area.contains(&at) {
            return None;
        }
        self.compose_input(input, font, window)
            .index(&input.text, at, cursor, area)
    }

    /// Paints the terminal's composition at the input cursor, the text after
    /// the cursor moved aside, and the IME's caret, or a heavier line under
    /// the clause it converts.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn paint_input_composition(
        &mut self,
        input: &Input,
        surface: &PaneSurfaceFrame,
        cursor: Bounds<Pixels>,
        area: Bounds<Pixels>,
        font: &Font,
        window: &mut Window,
        cx: &mut App,
    ) {
        if input.text.is_empty() {
            return;
        }
        let composed = self.compose_input(input, font, window);
        let width = composed.width;
        if let Some(cell_width) = self.drawn_cell_width()
            && composed.origin(cursor.origin, area) == cursor.origin
            && cursor.left() + width < area.right()
            && let Some(row) = after_cursor(surface)
            && let Some(tail) = pushed(row, (width / px(cell_width)).round() as usize)
        {
            let origin = cursor.origin + point(width, px(0.));
            window.with_content_mask(Some(ContentMask { bounds: area }), |window| {
                self.paint_frame(
                    &tail,
                    origin,
                    None,
                    Ground::Opaque,
                    cell_width,
                    font,
                    &[],
                    &[],
                    None,
                    None,
                    window,
                    cx,
                );
            });
        }
        composed.paint(self, cursor.origin, area, window);
        let at = composed.bounds(&input.text, input.selected.clone(), cursor, area);
        let mark = if input.selected.is_empty() {
            Bounds::new(at.origin, size(CARET_WIDTH, at.size.height))
        } else {
            Bounds::from_corners(
                point(at.left(), at.bottom() - CLAUSE_LINE),
                at.bottom_right(),
            )
        };
        window.paint_quad(fill(mark, rgb(self.theme.cursor)));
    }
}

#[cfg(test)]
#[path = "composition_cells_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "composition_window_tests.rs"]
mod window_tests;
