//! Puts split quads together again.
//!
//! GPUI paints a rounded or bordered quad as its interior and four strips:
//! the same quad under five clips that tile exactly. Sent apart they cost five
//! times as much and make a painter shade every edge several times.

use crate::{
    Op,
    geometry::{Area, Fix, Rect, Rgba},
    op::{Background, Paint},
};

/// The interior, top, bottom, left, right.
const MAX_PIECES: usize = 5;

struct Quad {
    rect: Rect,
    background: Background,
    border: Rgba,
    radii: [Fix; 4],
    widths: [Fix; 4],
    dashed: bool,
}

impl Quad {
    fn of(op: &Op) -> Option<Self> {
        match op.paint {
            Paint::Quad {
                rect,
                background,
                border,
                radii,
                widths,
                dashed,
            } => Some(Self {
                rect,
                background,
                border,
                radii,
                widths,
                dashed,
            }),
            _ => None,
        }
    }

    fn is_plain(&self) -> bool {
        self.radii == [Fix::ZERO; 4] && self.widths == [Fix::ZERO; 4]
    }

    fn is_piece_of(&self, whole: &Self) -> bool {
        self.rect == whole.rect
            && self.background == whole.background
            && self.border == whole.border
            && self.dashed == whole.dashed
    }

    fn is_same_shape(&self, whole: &Self) -> bool {
        self.radii == whole.radii && self.widths == whole.widths
    }

    /// Whether the plain background shows everywhere in `cell`: no border and
    /// no corner reaches into it.
    fn is_interior(&self, cell: Rect) -> bool {
        let (left, top) = (f64::from(self.rect.x), f64::from(self.rect.y));
        let (right, bottom) = (self.rect.right() as f64, self.rect.bottom() as f64);
        let [width_top, width_right, width_bottom, width_left] =
            self.widths.map(|width| f64::from(width.px()));
        let half = f64::from(self.rect.w.min(self.rect.h)) / 2.0;
        // Per corner: distance from it to a point, along x and y.
        let corners = [
            (1.0, left, width_left, 1.0, top, width_top),
            (-1.0, right, width_right, 1.0, top, width_top),
            (-1.0, right, width_right, -1.0, bottom, width_bottom),
            (1.0, left, width_left, -1.0, bottom, width_bottom),
        ];
        let points = [
            (f64::from(cell.x), f64::from(cell.y)),
            (cell.right() as f64, f64::from(cell.y)),
            (f64::from(cell.x), cell.bottom() as f64),
            (cell.right() as f64, cell.bottom() as f64),
        ];
        corners.iter().zip(self.radii).all(|(corner, radius)| {
            let (sign_x, edge_x, width_x, sign_y, edge_y, width_y) = *corner;
            let radius = f64::from(radius.px());
            // Larger radii overlap; the shader then draws another shape. The
            // slack is the rounding of a pill's radius to 1/16.
            radius <= half + 0.0625
                && points.iter().all(|(x, y)| {
                    let (x, y) = ((x - edge_x) * sign_x, (y - edge_y) * sign_y);
                    let in_corner =
                        x < radius && y < radius && radius > width_x && radius > width_y;
                    let (nx, ny) = (
                        (radius - x) / (radius - width_x),
                        (radius - y) / (radius - width_y),
                    );
                    x >= width_x && y >= width_y && (!in_corner || nx * nx + ny * ny <= 1.0)
                })
        })
    }
}

/// `ops` with every complete set of pieces replaced by one quad.
pub(crate) fn merge_quads(ops: &[Op]) -> Vec<Op> {
    let mut merged = Vec::with_capacity(ops.len());
    let mut rest = ops;
    while let Some((first, others)) = rest.split_first() {
        match merge_front(rest) {
            Some((count, op)) => {
                merged.push(op);
                rest = rest.get(count..).unwrap_or_default();
            }
            None => {
                merged.push(*first);
                rest = others;
            }
        }
    }
    merged
}

/// Merges the longest set of pieces at the front.
fn merge_front(ops: &[Op]) -> Option<(usize, Op)> {
    let first = Quad::of(ops.first()?)?;
    let second = Quad::of(ops.get(1)?)?;
    let whole = if first.is_plain() { second } else { first };
    if whole.is_plain() {
        return None;
    }
    let pieces: Vec<(Area, bool)> = ops
        .iter()
        .take(MAX_PIECES)
        .enumerate()
        .map_while(|(at, op)| {
            let quad = Quad::of(op).filter(|quad| quad.is_piece_of(&whole))?;
            let interior = at == 0 && quad.is_plain();
            let fits = (interior || quad.is_same_shape(&whole)) && (at == 0 || !op.group);
            fits.then_some((op.clip, interior))
        })
        .collect();
    (2..=pieces.len()).rev().find_map(|count| {
        let clip = joint(&whole, pieces.get(..count)?)?;
        let paint = Paint::Quad {
            rect: whole.rect,
            background: whole.background,
            border: whole.border,
            radii: whole.radii,
            widths: whole.widths,
            dashed: whole.dashed,
        };
        let group = ops.first()?.group;
        Some((count, Op { clip, group, paint }))
    })
}

/// The box around the pieces, if painting the whole quad there gives the same
/// pixels: no piece covers another, and what no piece or only the plain
/// interior covers lies inside the border and the corners.
fn joint(whole: &Quad, pieces: &[(Area, bool)]) -> Option<Area> {
    let rects: Vec<(Rect, bool)> = pieces
        .iter()
        .map(|(area, interior)| (area.rect(), *interior))
        .collect();
    let edges = |low: fn(&Rect) -> i64, high: fn(&Rect) -> i64| {
        let mut edges: Vec<i64> = rects
            .iter()
            .flat_map(|(rect, _)| [low(rect), high(rect)])
            .collect();
        edges.sort_unstable();
        edges.dedup();
        edges
    };
    let xs = edges(|rect| rect.x.into(), |rect| rect.right());
    let ys = edges(|rect| rect.y.into(), |rect| rect.bottom());
    let cell = |x: &[i64], y: &[i64]| match (x, y) {
        ([left, right], [top, bottom]) => {
            let edge = |value: &i64| i32::try_from(*value).unwrap_or(i32::MAX);
            Rect::from_edges(edge(left), edge(top), edge(right), edge(bottom))
        }
        _ => Rect::default(),
    };
    for y in ys.windows(2) {
        for x in xs.windows(2) {
            let cell = cell(x, y);
            let mut covering = rects.iter().filter(|(rect, _)| cell.is_inside(*rect));
            let by = covering.next();
            let shaded = by.is_some_and(|(_, interior)| !interior);
            let bare = by.is_none() && !whole.background.is_clear();
            if covering.next().is_some() || bare || (!shaded && !whole.is_interior(cell)) {
                return None;
            }
        }
    }
    let (left, right) = xs.first().zip(xs.last())?;
    let (top, bottom) = ys.first().zip(ys.last())?;
    let side = |value: i64| u16::try_from(value).ok();
    Some(Area {
        x: side(*left)?,
        y: side(*top)?,
        w: side(right - left)?,
        h: side(bottom - top)?,
    })
}
