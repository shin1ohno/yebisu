//! One coordinate system for painting, candidate rectangles and hit testing.
use gpui::{Bounds, Pixels, Point, Size, point, px, size};
use sheprd_client::protocol::{PaneSurfaceFrame, PaneSurfacePane, SurfaceRect};

use crate::{shell::style::metric, terminal};

mod pane_layout;
pub(crate) use pane_layout::PanePlacement;

/// How many of `rects` a line across them meets at most: side by side
/// (`.0`, along a row of cells) and stacked (`.1`). A flat row of N is
/// `(N, 1)`, a column of N `(1, N)`.
pub(crate) fn across(rects: &[SurfaceRect]) -> (usize, usize) {
    let meets = |at: u16, start: fn(&SurfaceRect) -> u16, len: fn(&SurfaceRect) -> u16| {
        rects
            .iter()
            .filter(|r| start(r) <= at && at < start(r).saturating_add(len(r).max(1)))
            .count()
    };
    let side = rects
        .iter()
        .map(|r| meets(r.y, |r| r.y, |r| r.height))
        .max()
        .unwrap_or(1);
    let stacked = rects
        .iter()
        .map(|r| meets(r.x, |r| r.x, |r| r.width))
        .max()
        .unwrap_or(1);
    (side.max(1), stacked.max(1))
}

#[derive(Clone, Copy, Default)]
pub(crate) struct InputGeometry {
    /// Actual cell area. The terminal chrome sits outside these bounds.
    pub grid: Bounds<Pixels>,
    pub cell_width: f32,
    pub cell_height: f32,
    /// The pane drawn between rows after a wheel scroll and how many rows
    /// below its grid position (issue #137 PR 4), set where it is painted.
    pub slide: Option<(SurfaceRect, f32)>,
    /// The gap between the terminal's edge and its cells.
    pub margin: TerminalMargin,
}

/// Settings › Fonts: the gap around the terminal's cells. Split panes keep
/// the padding inside their own borders.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum TerminalMargin {
    #[default]
    Standard,
    Narrow,
}

impl TerminalMargin {
    /// The horizontal and vertical gap in points.
    pub(crate) fn points(self) -> (f32, f32) {
        match self {
            // Selection.dc.html:77 and Rail.dc.html:86.
            Self::Standard => (14., 12.),
            Self::Narrow => (4., 4.),
        }
    }
}

impl InputGeometry {
    /// The geometry with the standard margin.
    #[cfg(test)]
    pub fn from_canvas(bounds: Bounds<Pixels>, cell_width: f32, cell_height: f32) -> Self {
        Self::with_margin(bounds, cell_width, cell_height, TerminalMargin::Standard)
    }

    pub fn with_margin(
        bounds: Bounds<Pixels>,
        cell_width: f32,
        cell_height: f32,
        margin: TerminalMargin,
    ) -> Self {
        let (x, y) = margin.points();
        Self {
            grid: inset(bounds, x, y, x, y),
            margin,
            cell_width,
            cell_height,
            slide: None,
        }
    }

    pub fn canvas_bounds(&self) -> Bounds<Pixels> {
        let (x, y) = self.margin.points();
        let padding = point(px(x), px(y));
        Bounds::from_corners(
            self.grid.origin - padding,
            self.grid.bottom_right() + padding,
        )
    }

    pub fn cursor(&self, surface: Option<&PaneSurfaceFrame>) -> Bounds<Pixels> {
        if let Some(surface) = surface.filter(|s| s.popup.is_none())
            && let Some(pane) = self.framed_panes(surface).into_iter().find(|placement| {
                surface
                    .frame
                    .cursor
                    .as_ref()
                    .map_or(placement.pane.focused, |cursor| {
                        terminal::in_rect(placement.pane.inner_rect, cursor.x, cursor.y)
                    })
            })
        {
            return terminal::input_cursor_bounds(
                Some(surface),
                if surface.frame.cursor.is_some() {
                    pane.frame_origin
                } else {
                    pane.body.origin
                },
                self.cell_width,
                self.cell_height,
            );
        }
        if let Some(popup) = surface.and_then(|s| s.popup.as_ref()) {
            let origin = self.area(surface).origin;
            let origin = popup.frame.cursor.as_ref().map_or(origin, |cursor| {
                origin + terminal::cursor_offset(cursor, self.cell_width, self.cell_height)
            });
            return Bounds::new(origin, size(px(self.cell_width), px(self.cell_height)));
        }
        terminal::input_cursor_bounds(surface, self.grid.origin, self.cell_width, self.cell_height)
    }

    /// Where input lands and its composition stays: the popup, or the cells of
    /// the pane that takes input.
    pub fn area(&self, surface: Option<&PaneSurfaceFrame>) -> Bounds<Pixels> {
        let grid = self.grid;
        let Some(surface) = surface else { return grid };
        let panes = self.framed_panes(surface);
        if let Some(popup) = &surface.popup
            && !panes.is_empty()
        {
            let popup_size = self.cell_size(popup.frame.width, popup.frame.height);
            return Bounds::new(
                point(
                    grid.left() + (grid.size.width - popup_size.width).max(px(0.)) / 2.,
                    grid.top() + (grid.size.height - popup_size.height).max(px(0.)) / 2.,
                ),
                popup_size,
            );
        }
        if let Some(placement) = panes.iter().find(|placement| placement.pane.focused) {
            // The body can hold a scrollbar column and part of a cell more.
            let rect = placement.pane.inner_rect;
            let cells = Bounds::new(
                placement.body.origin,
                self.cell_size(rect.width, rect.height),
            );
            return placement.body.intersect(&cells);
        }
        if surface.popup.is_none()
            && let Some(cursor) = &surface.frame.cursor
            && let Some(rect) = surface
                .panes
                .iter()
                .map(|pane| pane.inner_rect)
                .find(|rect| terminal::in_rect(*rect, cursor.x, cursor.y))
        {
            let offset = self.cell_size(rect.x, rect.y);
            let origin = grid.origin + point(offset.width, offset.height);
            return grid.intersect(&Bounds::new(
                origin,
                self.cell_size(rect.width, rect.height),
            ));
        }
        terminal::input_area(Some(surface), grid, self.cell_width, self.cell_height)
    }

    /// The cell drawn at `position`. A pane drawn between rows is hit where
    /// it is drawn, not at its grid position.
    pub fn cell_at(
        &self,
        surface: &PaneSurfaceFrame,
        position: Point<Pixels>,
        anchor: Option<(u16, u16)>,
    ) -> Option<(u16, u16)> {
        let cell = self.cell_at_rest(surface, position, anchor)?;
        let Some((rect, offset)) = self.slide.filter(|_| surface.popup.is_none()) else {
            return Some(cell);
        };
        if !terminal::in_rect(rect, cell.0, cell.1) {
            return Some(cell);
        }
        // The content is drawn `offset` rows below its grid position.
        let drawn = point(position.x, position.y - px(offset * self.cell_height));
        let (column, row) = self.cell_at_rest(surface, drawn, Some(cell))?;
        let last = rect.y.saturating_add(rect.height.saturating_sub(1));
        Some((column, row.clamp(rect.y, last)))
    }

    /// Where frame cell `(column, row)` is drawn, the inverse of `cell_at`:
    /// in the popup, in the pane whose cells hold it, or on the grid, and a
    /// pane drawn between rows where it is drawn. `None` when nothing on
    /// the surface draws the cell.
    pub fn cell_bounds(
        &self,
        surface: &PaneSurfaceFrame,
        (column, row): (u16, u16),
    ) -> Option<Bounds<Pixels>> {
        let (origin, rect) = if let Some(popup) = &surface.popup {
            (self.area(Some(surface)).origin, whole(&popup.frame))
        } else {
            let panes = self.framed_panes(surface);
            if panes.is_empty() {
                (self.grid.origin, whole(&surface.frame))
            } else {
                let placement = panes
                    .iter()
                    .find(|placement| terminal::in_rect(placement.pane.inner_rect, column, row))?;
                (placement.body.origin, placement.pane.inner_rect)
            }
        };
        if !terminal::in_rect(rect, column, row) {
            return None;
        }
        let mut at = origin
            + point(
                px(f32::from(column - rect.x) * self.cell_width),
                px(f32::from(row - rect.y) * self.cell_height),
            );
        if let Some((slid, offset)) = self.slide.filter(|_| surface.popup.is_none())
            && terminal::in_rect(slid, column, row)
        {
            at.y += px(offset * self.cell_height);
        }
        Some(Bounds::new(at, self.cell_size(1, 1)))
    }

    fn cell_at_rest(
        &self,
        surface: &PaneSurfaceFrame,
        position: Point<Pixels>,
        anchor: Option<(u16, u16)>,
    ) -> Option<(u16, u16)> {
        if let Some(popup) = &surface.popup {
            let area = self.area(Some(surface));
            if anchor.is_none() && !area.contains(&position) {
                return None;
            }
            return self.cell_in(position - area.origin, whole(&popup.frame));
        }
        let panes = self.framed_panes(surface);
        if !panes.is_empty() {
            let placement = panes.iter().find(|placement| {
                anchor.map_or_else(
                    || placement.body.contains(&position),
                    |(x, y)| terminal::in_rect(placement.pane.inner_rect, x, y),
                )
            })?;
            let rect = placement.pane.inner_rect;
            let body = placement.body;
            return self.cell_in(
                point(
                    position.x.clamp(body.left(), body.right()) - body.left(),
                    position.y.clamp(body.top(), body.bottom()) - body.top(),
                ),
                rect,
            );
        }
        let grid = self.grid;
        if anchor.is_none() && !self.contains(position) {
            return None;
        }
        self.cell_in(position - grid.origin, whole(&surface.frame))
    }

    fn cell_in(&self, relative: Point<Pixels>, rect: SurfaceRect) -> Option<(u16, u16)> {
        // Reversing a painted coordinate can lose a fraction of a point of
        // precision after adding and subtracting the translated grid origin.
        let cell = |offset: Pixels, extent: f32| {
            (f32::from(offset) / extent + 0.0001).floor().max(0.) as u16
        };
        let x = cell(relative.x, self.cell_width);
        let y = cell(relative.y, self.cell_height);
        Some((
            rect.x.saturating_add(x.min(rect.width.checked_sub(1)?)),
            rect.y.saturating_add(y.min(rect.height.checked_sub(1)?)),
        ))
    }

    pub fn contains(&self, point: Point<Pixels>) -> bool {
        self.grid.contains(&point)
    }

    fn cell_size(&self, width: u16, height: u16) -> Size<Pixels> {
        size(
            px(f32::from(width) * self.cell_width),
            px(f32::from(height) * self.cell_height),
        )
    }
}

fn whole(frame: &sheprd_client::protocol::FrameData) -> SurfaceRect {
    SurfaceRect {
        x: 0,
        y: 0,
        width: frame.width,
        height: frame.height,
    }
}

fn inset(bounds: Bounds<Pixels>, left: f32, top: f32, right: f32, bottom: f32) -> Bounds<Pixels> {
    Bounds::new(
        bounds.origin + point(px(left), px(top)),
        size(
            (bounds.size.width - px(left + right)).max(px(0.)),
            (bounds.size.height - px(top + bottom)).max(px(0.)),
        ),
    )
}

#[cfg(test)]
#[path = "input_geometry/cell_bounds_tests.rs"]
mod cell_bounds_tests;
