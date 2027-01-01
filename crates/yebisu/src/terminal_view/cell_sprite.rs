//! Cell-sized shapes no quad can draw: the solid prompt separators and the
//! branch drawing characters of commit graphs (U+F5D2..=U+F60D, first
//! specified by Kitty). Each becomes a small SVG of the cell's own device
//! pixels, which GPUI rasterizes once with full edge coverage into the atlas
//! its glyphs use. `paint_path` samples a pixel only four times, so slanted
//! edges step and thin tips vanish.
use super::{graphics::CellSeparator, graphics::light_bands, grid::grid_corners};
use gpui::{App, Bounds, Pixels, Point, Rgba, SharedString, TransformationMatrix, Window, size};
use std::{collections::HashMap, fmt::Write as _, sync::Arc};

/// Shapes at the cell sizes in use; a zoom starts over well before memory
/// matters. The textures are GPUI's, so forgetting an entry frees no pixels
/// anything still shows.
const CACHE_LIMIT: usize = 512;
/// The widest or tallest cell drawn this way, in device pixels.
const MAX_SIDE: f32 = 2_048.;

const UP: u8 = 1;
const RIGHT: u8 = 2;
const DOWN: u8 = 4;
const LEFT: u8 = 8;
const ACROSS: u8 = LEFT | RIGHT;
const ALONG: u8 = UP | DOWN;

/// One shape. An edge is one of the four bits above; an arc joins the two
/// edges of its bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Sprite {
    Separator(CellSeparator),
    /// A line fading out toward an edge.
    Fade(u8),
    /// A line between two opposite edges, or none (0), and up to two arcs.
    Turns(u8, [u8; 2]),
    /// A commit, joined to the edges of its bits.
    Node {
        arms: u8,
        filled: bool,
    },
}

/// `Turns` in code point order from U+F5D6.
const TURNS: [(u8, [u8; 2]); 24] = {
    const BR: u8 = DOWN | RIGHT;
    const BL: u8 = DOWN | LEFT;
    const TR: u8 = UP | RIGHT;
    const TL: u8 = UP | LEFT;
    [
        (0, [BR, 0]),
        (0, [BL, 0]),
        (0, [TR, 0]),
        (0, [TL, 0]),
        (ALONG, [TR, 0]),
        (ALONG, [BR, 0]),
        (0, [TR, BR]),
        (ALONG, [TL, 0]),
        (ALONG, [BL, 0]),
        (0, [TL, BL]),
        (ACROSS, [BL, 0]),
        (ACROSS, [BR, 0]),
        (0, [BR, BL]),
        (ACROSS, [TL, 0]),
        (ACROSS, [TR, 0]),
        (0, [TR, TL]),
        (ALONG, [TL, TR]),
        (ALONG, [BL, BR]),
        (ACROSS, [BL, TL]),
        (ACROSS, [TR, BR]),
        (ALONG, [TL, BR]),
        (ALONG, [TR, BL]),
        (ACROSS, [TL, BR]),
        (ACROSS, [TR, BL]),
    ]
};

/// `Node` arms in code point order from U+F5EE, a filled and a hollow one each.
const ARMS: [u8; 16] = [
    0,
    RIGHT,
    LEFT,
    ACROSS,
    DOWN,
    UP,
    ALONG,
    RIGHT | DOWN,
    LEFT | DOWN,
    UP | RIGHT,
    UP | LEFT,
    ALONG | RIGHT,
    ALONG | LEFT,
    ACROSS | DOWN,
    ACROSS | UP,
    ACROSS | ALONG,
];

impl Sprite {
    pub(super) fn from_symbol(symbol: &str) -> Option<Self> {
        // Three UTF-8 bytes from U+E000 on; most of any grid stops here.
        if symbol.len() != 3 || symbol.as_bytes()[0] < 0xee {
            return None;
        }
        if let Some(separator) = CellSeparator::from_symbol(symbol) {
            return Some(Self::Separator(separator));
        }
        // Three bytes from 0xee on are one character, with nothing combined.
        let code = symbol.chars().next()? as u32;
        Some(match code {
            0xf5d2 => Self::Fade(RIGHT),
            0xf5d3 => Self::Fade(LEFT),
            0xf5d4 => Self::Fade(DOWN),
            0xf5d5 => Self::Fade(UP),
            0xf5d6..=0xf5ed => {
                let (line, arcs) = TURNS[(code - 0xf5d6) as usize];
                Self::Turns(line, arcs)
            }
            0xf5ee..=0xf60d => Self::Node {
                arms: ARMS[((code - 0xf5ee) / 2) as usize],
                filled: code.is_multiple_of(2),
            },
            _ => return None,
        })
    }
}

/// A cell in device pixels, with the bands light box-drawing lines take in
/// it, so shapes meet the lines of the cells beside them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Cell {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) stroke: u32,
    /// The vertical line's left edge and the horizontal line's top.
    pub(super) column: u32,
    pub(super) row: u32,
}

impl Cell {
    /// `cell` as laid out, and its corners as snapped to device pixels.
    pub(super) fn new(
        cell: Bounds<Pixels>,
        near: Point<Pixels>,
        far: Point<Pixels>,
        scale: f32,
    ) -> Option<Self> {
        let device = |value: Pixels| (f32::from(value) * scale).round();
        let (left, top) = (device(near.x), device(near.y));
        let (width, height) = (device(far.x) - left, device(far.y) - top);
        let sides = 1. ..=MAX_SIDE;
        if !sides.contains(&width) || !sides.contains(&height) {
            return None;
        }
        let (stroke, column, row) = light_bands(cell, scale);
        let stroke = stroke.min(width).min(height);
        Some(Self {
            width: width as u32,
            height: height as u32,
            stroke: stroke as u32,
            column: (column - left).clamp(0., width - stroke) as u32,
            row: (row - top).clamp(0., height - stroke) as u32,
        })
    }
}

/// `sprite` as an SVG document whose units are the cell's device pixels.
pub(super) fn svg(sprite: Sprite, cell: Cell) -> String {
    let Cell {
        width: w,
        height: h,
        stroke: t,
        column,
        row,
    } = cell;
    let (wide, high, thick) = (w as f32, h as f32, t as f32);
    let (cx, cy) = (column as f32 + thick / 2., row as f32 + thick / 2.);
    let mut svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}">"#
    );
    // Writing to a string cannot fail.
    let mut shape = |text: std::fmt::Arguments<'_>| {
        let _ = svg.write_fmt(text);
    };
    match sprite {
        Sprite::Separator(separator) => {
            let (from, to, sweep) = match separator {
                CellSeparator::RightTriangle | CellSeparator::RightRound => (0, w, 1),
                CellSeparator::LeftTriangle | CellSeparator::LeftRound => (w, 0, 0),
            };
            let middle = high / 2.;
            match separator {
                CellSeparator::RightTriangle | CellSeparator::LeftTriangle => {
                    shape(format_args!(
                        r#"<path d="M{from} 0L{to} {middle}L{from} {h}Z"/>"#
                    ));
                }
                CellSeparator::RightRound | CellSeparator::LeftRound => {
                    shape(format_args!(
                        r#"<path d="M{from} 0A{w} {middle} 0 0 {sweep} {from} {h}Z"/>"#
                    ));
                }
            }
        }
        Sprite::Fade(edge) => {
            let across = edge & ACROSS != 0;
            // From the opaque end to the edge it fades toward.
            let (from, to) = if edge & (RIGHT | DOWN) != 0 {
                (0, 1)
            } else {
                (1, 0)
            };
            let axis = if across { 'x' } else { 'y' };
            let other = if across { 'y' } else { 'x' };
            shape(format_args!(
                r##"<linearGradient id="f" {axis}1="{from}" {axis}2="{to}" {other}1="0" {other}2="0"><stop offset="0"/><stop offset="1" stop-opacity="0"/></linearGradient>"##
            ));
            let (x, y, width, height) = if across {
                (0, row, w, t)
            } else {
                (column, 0, t, h)
            };
            shape(format_args!(
                r#"<rect fill="url(#f)" x="{x}" y="{y}" width="{width}" height="{height}"/>"#
            ));
        }
        Sprite::Turns(line, arcs) => {
            if line == ACROSS {
                shape(format_args!(
                    r#"<rect y="{row}" width="{w}" height="{t}"/>"#
                ));
            } else if line == ALONG {
                shape(format_args!(
                    r#"<rect x="{column}" width="{t}" height="{h}"/>"#
                ));
            }
            for arc in arcs.into_iter().filter(|arc| *arc != 0) {
                let (side, end_x) = if arc & RIGHT != 0 {
                    (1., wide)
                } else {
                    (-1., 0.)
                };
                let (down, end_y) = if arc & DOWN != 0 {
                    (1., high)
                } else {
                    (-1., 0.)
                };
                // The largest round turn that fits, straight from there on.
                let radius = (end_x - cx).abs().min((end_y - cy).abs());
                let sweep = u8::from(side == down);
                shape(format_args!(
                    r##"<path fill="none" stroke="#000" stroke-width="{t}" d="M{cx} {end_y}V{}A{radius} {radius} 0 0 {sweep} {} {cy}H{end_x}"/>"##,
                    cy + down * radius,
                    cx + side * radius,
                ));
            }
        }
        Sprite::Node { arms, filled } => {
            let radius = cx.min(cy).min(wide - cx).min(high - cy);
            // Arms end inside the ring's stroke, leaving a hollow node empty.
            let reach = (radius - thick / 2.).max(0.);
            for (edge, x, y, width, height) in [
                (UP, column as f32, 0., thick, cy - reach),
                (RIGHT, cx + reach, row as f32, wide - cx - reach, thick),
                (DOWN, column as f32, cy + reach, thick, high - cy - reach),
                (LEFT, 0., row as f32, cx - reach, thick),
            ] {
                if arms & edge != 0 {
                    shape(format_args!(
                        r#"<rect x="{x}" y="{y}" width="{width}" height="{height}"/>"#
                    ));
                }
            }
            if filled {
                shape(format_args!(
                    r#"<circle cx="{cx}" cy="{cy}" r="{radius}"/>"#
                ));
            } else {
                shape(format_args!(
                    r##"<circle fill="none" stroke="#000" stroke-width="{t}" cx="{cx}" cy="{cy}" r="{reach}"/>"##
                ));
            }
        }
    }
    svg.push_str("</svg>");
    svg
}

/// The atlas key and document of each shape at each cell size.
#[derive(Default)]
pub(super) struct Sprites {
    documents: HashMap<(Sprite, Cell), (SharedString, Arc<str>)>,
    /// Shapes that had to be drawn as paths.
    #[cfg(test)]
    pub(super) coarse: usize,
}

impl Sprites {
    fn get(&mut self, sprite: Sprite, cell: Cell) -> (SharedString, Arc<str>) {
        if self.documents.len() >= CACHE_LIMIT && !self.documents.contains_key(&(sprite, cell)) {
            self.documents.clear();
        }
        self.documents
            .entry((sprite, cell))
            .or_insert_with(|| {
                (
                    format!("yebisu-cell/{sprite:?}/{cell:?}").into(),
                    svg(sprite, cell).into(),
                )
            })
            .clone()
    }

    /// Paints `sprite` over `cell`, laid out from `origin`. `None` when it
    /// cannot be drawn and the font's glyph has to stand in for it.
    pub(super) fn paint(
        &mut self,
        sprite: Sprite,
        origin: Point<Pixels>,
        cell: Bounds<Pixels>,
        color: Rgba,
        window: &mut Window,
        cx: &App,
    ) -> Option<Bounds<Pixels>> {
        let far = cell.origin + gpui::point(cell.size.width, cell.size.height);
        let (near, far) = grid_corners(window, origin, cell.origin, far);
        let placed = Bounds::new(origin + cell.origin, cell.size);
        let pixels = Cell::new(placed, near, far, window.scale_factor())?;
        let bounds = Bounds::new(near, size(far.x - near.x, far.y - near.y));
        let (key, svg) = self.get(sprite, pixels);
        let drawn = window.paint_svg(
            bounds,
            key,
            Some(svg.as_bytes()),
            TransformationMatrix::unit(),
            color.into(),
            cx,
        );
        if drawn.is_ok() {
            return Some(Bounds::from_corners(near, far));
        }
        // Coarser edges are better than a hole in the prompt.
        let Sprite::Separator(separator) = sprite else {
            return None;
        };
        let path = separator.path(near, far).ok()?;
        let bounds = path.bounds;
        window.paint_path(path, color);
        #[cfg(test)]
        {
            self.coarse += 1;
        }
        Some(bounds)
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.documents.len()
    }
}
