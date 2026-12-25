//! An uncommitted composition on the terminal's cells. Each character takes
//! the cells it will have once committed, so a commit moves nothing, and the
//! painting, the IME's candidate bounds and hit testing share one layout.
//! What stands after the cursor moves aside for the text being composed, as
//! in any text field, instead of disappearing under it.
use super::{Ground, TerminalPainter, composition, fit::Fitted};
use crate::{handoff::cells::continuations, input::Input};
use gpui::{
    App, Bounds, ContentMask, Font, Pixels, Point, Rgba, ShapedLine, Window, fill, point, px, rgb,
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
    /// Whether the clusters are on cells; a text field's text is one line.
    on_cells: bool,
}

impl Composed {
    /// The left edge of the character at byte `index`, or the text's end.
    pub(super) fn x_for_index(&self, index: usize) -> Pixels {
        let Some(cluster) = self
            .clusters
            .iter()
            .rfind(|cluster| cluster.start <= index)
            .filter(|_| index < self.len)
        else {
            return self.width;
        };
        if !self.on_cells {
            return cluster.line.x_for_index(index);
        }
        if index == cluster.start {
            cluster.x
        } else {
            cluster.x + cluster.width
        }
    }

    /// The byte index of the character edge nearest to `x`.
    pub(super) fn closest_index_for_x(&self, x: Pixels) -> usize {
        if let ([whole], false) = (self.clusters.as_slice(), self.on_cells) {
            return whole.line.closest_index_for_x(x);
        }
        self.clusters
            .iter()
            .find(|cluster| x < cluster.x + cluster.width / 2.)
            .map_or(self.len, |cluster| cluster.start)
    }

    pub(super) fn paint(
        &self,
        origin: Point<Pixels>,
        height: Pixels,
        metrics: Option<(Pixels, Pixels)>,
        color: Rgba,
        window: &mut Window,
    ) -> gpui::Result<()> {
        self.clusters.iter().try_for_each(|cluster| {
            let at = origin + point(cluster.x, px(0.));
            let line = &cluster.line;
            let metrics = metrics.unwrap_or((line.ascent, line.descent));
            Fitted::new(line, at, cluster.width, height, metrics).paint(line, color, window)
        })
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
        let Some(cell_width) = self.cell_width else {
            let line = self.shape(font, 0, &drawn, window);
            return Composed {
                len: text.len(),
                width: line.width,
                on_cells: false,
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
            on_cells: true,
        }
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
        let width = self.compose(&input.text, font, window).width;
        if let Some(cell_width) = self.cell_width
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
        self.paint_composition(&input.text, cursor.origin, area, font, window);
        let at = self.composition_bounds(
            &input.text,
            input.selected.clone(),
            cursor,
            area,
            font,
            window,
        );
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
