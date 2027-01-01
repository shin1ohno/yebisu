//! The eight paint operations, in device pixels.

use std::hash::{Hash, Hasher};

use crate::{
    Error, Result,
    error::within,
    geometry::{Area, Fix, Matrix, Rect, Rgba},
    limits::{
        MAX_ANGLE, MAX_PATTERN, MAX_SIGMA, MAX_STOP, MAX_THICKNESS, MIN_PATTERN, MIN_STOP_DISTANCE,
    },
    path::PathShape,
    tile::{Tile, TileFormat},
};

/// Painted front to back in list order, each cut to `clip` without
/// antialiasing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Op {
    pub clip: Area,
    /// Starts a new draw-order group: everything before it is below it. A
    /// painter that sorts within a group must not sort across this mark.
    pub group: bool,
    pub paint: Paint,
}

/// Radii are in the order top left, top right, bottom right, bottom left and
/// are not limited to the size: painters limit them to half the short side.
/// Widths are top, right, bottom, left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Paint {
    Fill {
        rect: Rect,
        color: Rgba,
    },
    Quad {
        rect: Rect,
        background: Background,
        border: Rgba,
        radii: [Fix; 4],
        widths: [Fix; 4],
        dashed: bool,
    },
    Shadow {
        /// What is blurred: the silhouette, or the hole of an inset shadow.
        shape: Rect,
        radii: [Fix; 4],
        /// Standard deviation of the blur, not the CSS radius.
        sigma: Fix,
        color: Rgba,
        inset: Option<Inset>,
    },
    Path {
        path: u32,
        x: i32,
        y: i32,
        background: Background,
    },
    /// An underline or strikethrough. Wavy ones are three thicknesses high.
    Line {
        x: i32,
        y: i32,
        width: u32,
        thickness: u16,
        color: Rgba,
        wavy: bool,
    },
    /// A coverage tile, stretched over `rect` and tinted.
    Mask {
        tile: u32,
        rect: Rect,
        color: Rgba,
        matrix: Option<Matrix>,
    },
    /// A picture, or the part `source` of it, stretched over `rect`.
    Image {
        tile: u32,
        rect: Rect,
        /// In pixels of the tile, always inside it; `None` is all of it.
        source: Option<Area>,
        radii: [Fix; 4],
        opacity: u8,
        gray: bool,
    },
    /// Where the host's window shows something that has no pixels here.
    Hole {
        rect: Rect,
        color: Rgba,
        id: u32,
    },
}

/// The element an inset shadow falls into.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Inset {
    pub rect: Rect,
    pub radii: [Fix; 4],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Background {
    Solid(Rgba),
    /// Two stops along `angle` degrees; the closed form is GPUI's, not CSS's.
    /// The stops are never closer than [`MIN_STOP_DISTANCE`].
    Linear {
        oklab: bool,
        angle: f32,
        stops: [Stop; 2],
    },
    /// Diagonal stripes; device pixels.
    Slash {
        color: Rgba,
        width: f32,
        interval: f32,
    },
    /// Device pixels.
    Checker {
        color: Rgba,
        cell: f32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stop {
    pub color: Rgba,
    /// 0 to 1 across the box; values outside are legal.
    pub at: f32,
}

/// What ids in operations refer to.
pub(crate) trait Resources {
    fn tile(&self, id: u32) -> Option<&Tile>;
    fn path(&self, id: u32) -> Option<&PathShape>;
}

impl Background {
    /// Whether this paints nothing.
    pub(crate) fn is_clear(&self) -> bool {
        match *self {
            Self::Solid(color) | Self::Slash { color, .. } | Self::Checker { color, .. } => {
                color.a == 0
            }
            Self::Linear { stops, .. } => stops.iter().all(|stop| stop.color.a == 0),
        }
    }

    fn check(&self) -> Result<()> {
        match *self {
            Self::Solid(_) => Ok(()),
            Self::Linear { angle, stops, .. } => {
                within("gradient angle", angle, -MAX_ANGLE, MAX_ANGLE)?;
                let [from, to] = stops.map(|stop| stop.at);
                within("gradient stop", from, -MAX_STOP, MAX_STOP)?;
                within("gradient stop", to, -MAX_STOP, MAX_STOP)?;
                if (to - from).abs() < MIN_STOP_DISTANCE {
                    return Err(Error::Range("gradient stop"));
                }
                Ok(())
            }
            Self::Slash {
                width, interval, ..
            } => {
                within("stripe width", width, 0.0, MAX_PATTERN)?;
                within("stripe interval", interval, 0.0, MAX_PATTERN)?;
                within("stripe period", width + interval, MIN_PATTERN, MAX_PATTERN)
            }
            Self::Checker { cell, .. } => within("checker cell", cell, MIN_PATTERN, MAX_PATTERN),
        }
    }

    fn hash_bits(&self, state: &mut impl Hasher) {
        std::mem::discriminant(self).hash(state);
        match *self {
            Self::Solid(color) => color.hash(state),
            Self::Linear {
                oklab,
                angle,
                stops,
            } => {
                (oklab, angle.to_bits()).hash(state);
                stops
                    .map(|stop| (stop.color, stop.at.to_bits()))
                    .hash(state);
            }
            Self::Slash {
                color,
                width,
                interval,
            } => (color, width.to_bits(), interval.to_bits()).hash(state),
            Self::Checker { color, cell } => (color, cell.to_bits()).hash(state),
        }
    }
}

impl Paint {
    /// The point that moves when the operation moves.
    pub fn position(&self) -> [i32; 2] {
        match *self {
            Self::Fill { rect, .. }
            | Self::Quad { rect, .. }
            | Self::Mask { rect, .. }
            | Self::Image { rect, .. }
            | Self::Hole { rect, .. }
            | Self::Shadow { shape: rect, .. } => [rect.x, rect.y],
            Self::Path { x, y, .. } | Self::Line { x, y, .. } => [x, y],
        }
    }

    /// The same operation somewhere else; `None` outside the range.
    pub(crate) fn moved(&self, dx: i32, dy: i32) -> Option<Self> {
        let mut moved = *self;
        match &mut moved {
            Self::Fill { rect, .. }
            | Self::Quad { rect, .. }
            | Self::Mask { rect, .. }
            | Self::Image { rect, .. }
            | Self::Hole { rect, .. } => *rect = rect.moved(dx, dy)?,
            Self::Shadow { shape, inset, .. } => {
                *shape = shape.moved(dx, dy)?;
                if let Some(inset) = inset {
                    inset.rect = inset.rect.moved(dx, dy)?;
                }
            }
            Self::Path { x, y, .. } => {
                let origin = Rect::from_edges(*x, *y, *x, *y).moved(dx, dy)?;
                (*x, *y) = (origin.x, origin.y);
            }
            Self::Line { x, y, width, .. } => {
                let line = Rect {
                    x: *x,
                    y: *y,
                    w: *width,
                    h: 0,
                };
                let line = line.moved(dx, dy)?;
                (*x, *y) = (line.x, line.y);
            }
        }
        Some(moved)
    }

    /// Everything but the position, for finding the operation again.
    pub(crate) fn hash_content(&self, state: &mut impl Hasher) {
        std::mem::discriminant(self).hash(state);
        match *self {
            Self::Fill { rect, color } => (rect.w, rect.h, color).hash(state),
            Self::Quad {
                rect,
                background,
                border,
                radii,
                widths,
                dashed,
            } => {
                (rect.w, rect.h, border, radii, widths, dashed).hash(state);
                background.hash_bits(state);
            }
            Self::Shadow {
                shape,
                radii,
                sigma,
                color,
                inset,
            } => {
                (shape.w, shape.h, radii, sigma, color).hash(state);
                inset
                    .map(|Inset { rect, radii }| {
                        let dx = rect.x.wrapping_sub(shape.x);
                        let dy = rect.y.wrapping_sub(shape.y);
                        (dx, dy, rect.w, rect.h, radii)
                    })
                    .hash(state);
            }
            Self::Path {
                path, background, ..
            } => {
                path.hash(state);
                background.hash_bits(state);
            }
            Self::Line {
                width,
                thickness,
                color,
                wavy,
                ..
            } => (width, thickness, color, wavy).hash(state),
            Self::Mask {
                tile,
                rect,
                color,
                matrix,
            } => {
                (tile, rect.w, rect.h, color).hash(state);
                matrix
                    .map(|matrix| {
                        let bits = f32::to_bits;
                        (matrix.linear.map(bits), matrix.translation.map(bits))
                    })
                    .hash(state);
            }
            Self::Image {
                tile,
                rect,
                source,
                radii,
                opacity,
                gray,
            } => (tile, rect.w, rect.h, source, radii, opacity, gray).hash(state),
            Self::Hole { rect, color, id } => (rect.w, rect.h, color, id).hash(state),
        }
    }

    /// Every pixel the operation can touch; `None` when that is not known
    /// without the matrix or the path.
    pub(crate) fn extent(&self, resources: &impl Resources) -> Option<Rect> {
        match *self {
            Self::Fill { rect, .. }
            | Self::Quad { rect, .. }
            | Self::Image { rect, .. }
            | Self::Hole { rect, .. }
            | Self::Mask {
                rect, matrix: None, ..
            } => Some(rect),
            Self::Mask { .. } => None,
            Self::Shadow {
                shape,
                sigma,
                inset,
                ..
            } => Some(shadow_extent(shape, sigma, inset)),
            Self::Path { path, x, y, .. } => {
                let [left, top, width, height] = resources.path(path)?.bounds();
                let (left, top) = (f64::from(left), f64::from(top));
                let edges = [
                    left.floor(),
                    top.floor(),
                    (left + f64::from(width)).ceil(),
                    (top + f64::from(height)).ceil(),
                ];
                let [left, top, right, bottom] = edges.map(|edge| edge as i32);
                Rect::from_edges(left, top, right, bottom).moved(x, y)
            }
            Self::Line {
                x,
                y,
                width,
                thickness,
                wavy,
                ..
            } => Some(Rect {
                x,
                y,
                w: width,
                h: u32::from(thickness) * if wavy { 3 } else { 1 },
            }),
        }
    }

    /// Whether a receiver may use this: every number in range, every id alive
    /// and of the right kind.
    pub(crate) fn check(&self, resources: &impl Resources) -> Result<()> {
        match *self {
            Self::Fill { rect, .. } | Self::Hole { rect, .. } => rect.check(),
            Self::Quad {
                rect, background, ..
            } => {
                rect.check()?;
                background.check()
            }
            Self::Shadow {
                shape,
                sigma,
                inset,
                ..
            } => {
                shape.check()?;
                within("shadow sigma", sigma.px(), 0.0, MAX_SIGMA)?;
                inset.map_or(Ok(()), |inset| inset.rect.check())
            }
            Self::Path {
                path,
                x,
                y,
                background,
            } => {
                if resources.path(path).is_none() {
                    return Err(Error::Missing {
                        what: "path",
                        id: path,
                    });
                }
                Rect::from_edges(x, y, x, y).check()?;
                background.check()
            }
            Self::Line {
                x,
                y,
                width,
                thickness,
                ..
            } => {
                if !(1..=MAX_THICKNESS).contains(&thickness) {
                    return Err(Error::Range("line thickness"));
                }
                Rect {
                    x,
                    y,
                    w: width,
                    h: 0,
                }
                .check()
            }
            Self::Mask {
                tile, rect, matrix, ..
            } => {
                tile_of(resources, tile, TileFormat::Coverage)?;
                rect.check()?;
                matrix.map_or(Ok(()), |matrix| matrix.check())
            }
            Self::Image {
                tile, rect, source, ..
            } => {
                let tile = tile_of(resources, tile, TileFormat::Bgra)?;
                rect.check()?;
                let Some(source) = source else {
                    return Ok(());
                };
                if source.is_empty() {
                    return Err(Error::Range("image source"));
                }
                source.check_inside(Area::window(tile.width(), tile.height()))
            }
        }
    }
}

impl Op {
    /// Shadow pixels this operation makes the painter compute.
    pub(crate) fn shadow_pixels(&self) -> u64 {
        match self.paint {
            Paint::Shadow {
                shape,
                sigma,
                inset,
                ..
            } => self.clip.crop(shadow_extent(shape, sigma, inset)).pixels(),
            _ => 0,
        }
    }

    /// Pixels this operation paints over.
    pub(crate) fn painted_pixels(&self, resources: &impl Resources) -> u64 {
        let extent = match self.paint {
            Paint::Mask {
                rect,
                matrix: Some(matrix),
                ..
            } => Some(matrix.extent(rect)),
            Paint::Path { path, x, y, .. } => {
                resources.path(path).and_then(|path| path.extent(x, y))
            }
            paint => paint.extent(resources),
        };
        extent
            .map_or(self.clip, |extent| self.clip.crop(extent))
            .pixels()
    }

    /// Lines and curves this operation makes the painter fill.
    pub(crate) fn painted_segments(&self, resources: &impl Resources) -> u64 {
        match self.paint {
            Paint::Path { path, .. } => resources
                .path(path)
                .map_or(0, |path| path.segment_count() as u64),
            _ => 0,
        }
    }
}

/// Three standard deviations around a drop shadow, as GPUI paints it.
fn shadow_extent(shape: Rect, sigma: Fix, inset: Option<Inset>) -> Rect {
    match inset {
        Some(inset) => inset.rect,
        None => shape.outset((sigma.px() * 3.0).ceil() as u32),
    }
}

fn tile_of(resources: &impl Resources, id: u32, format: TileFormat) -> Result<&Tile> {
    let tile = resources
        .tile(id)
        .ok_or(Error::Missing { what: "tile", id })?;
    if tile.format() != format {
        return Err(Error::Range("tile format"));
    }
    Ok(tile)
}
