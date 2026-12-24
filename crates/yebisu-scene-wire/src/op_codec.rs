//! One paint operation: `u8 kind, u8 flags, u16 mask index`, then its values:
//!
//! ```text
//! 1 FILL    rect, rgba
//! 2 QUAD    rect, background, border rgba, 4 radii, 4 widths      1 DASHED
//! 3 SHADOW  shape rect, 4 radii, sigma, rgba                      1 INSET: rect, 4 radii
//! 4 PATH    u32 path, x, y, background
//! 5 LINE    x, y, width, u16 thickness, rgba                      1 WAVY
//! 6 MASK    u32 tile, x, y, rgba       1 SIZED: width, height     2 MATRIX: 6 f32
//! 7 IMAGE   u32 tile, rect, u8 opacity                            1 GRAY
//!                                      2 SOURCE: 4 u16 in the tile, 4 ROUND: 4 radii
//! 8 HOLE    rect, rgba, u32 id
//!
//! background: 0 rgba
//!             1 u8 Oklab, f32 angle, 2 * (rgba, f32 stop)
//!             2 rgba, f32 stripe width, f32 interval
//!             3 rgba, f32 cell
//! ```
//!
//! A rect is x, y, width, height. Positions are `i16` and sizes `u16`; flag
//! `WIDE` (0x40) makes them `i32` and `u32`. Flag 0x80 starts a group. Radii,
//! border widths and sigma are `u16` in 1/16 px; radii go clockwise from the top
//! left, widths from the top. Without `SIZED` a mask is as large as its tile.

use crate::{
    Error, Result,
    bytes::{Put, Reader},
    geometry::{Area, Fix, Matrix, Rect, Rgba},
    op::{Background, Inset, Op, Paint, Resources, Stop},
};

const FILL: u8 = 1;
const QUAD: u8 = 2;
const SHADOW: u8 = 3;
const PATH: u8 = 4;
const LINE: u8 = 5;
const MASK: u8 = 6;
const IMAGE: u8 = 7;
const HOLE: u8 = 8;

const GROUP: u8 = 0x80;
const WIDE: u8 = 0x40;
const DASHED: u8 = 1;
const INSET: u8 = 1;
const WAVY: u8 = 1;
const SIZED: u8 = 1;
const MATRIX: u8 = 2;
const GRAY: u8 = 1;
const SOURCE: u8 = 2;
const ROUND: u8 = 4;

const SOLID: u8 = 0;
const LINEAR: u8 = 1;
const SLASH: u8 = 2;
const CHECKER: u8 = 3;

/// Appends one operation. Its values are already checked.
pub(crate) fn put_op(out: &mut Vec<u8>, op: &Op, mask: u16, resources: &impl Resources) {
    let start = out.len();
    let group = if op.group { GROUP } else { 0 };
    if !put_paint(out, &op.paint, mask, group, resources) {
        out.truncate(start);
        put_paint(out, &op.paint, mask, group | WIDE, resources);
    }
}

/// Returns false when a value needs `WIDE`.
fn put_paint(
    out: &mut Vec<u8>,
    paint: &Paint,
    mask: u16,
    mut flags: u8,
    resources: &impl Resources,
) -> bool {
    let start = out.len();
    let mut coordinates = Coordinates {
        wide: flags & WIDE != 0,
        fits: true,
    };
    let numbers = &mut coordinates;
    let mut head = |out: &mut Vec<u8>, kind: u8, more: u8| {
        flags |= more;
        out.put(&[kind, flags]);
        out.put_u16(mask);
    };
    match *paint {
        Paint::Fill { rect, color } => {
            head(out, FILL, 0);
            numbers.rect(out, rect);
            color.put(out);
        }
        Paint::Quad {
            rect,
            background,
            border,
            radii,
            widths,
            dashed,
        } => {
            head(out, QUAD, if dashed { DASHED } else { 0 });
            numbers.rect(out, rect);
            put_background(out, &background);
            border.put(out);
            put_fixes(out, radii);
            put_fixes(out, widths);
        }
        Paint::Shadow {
            shape,
            radii,
            sigma,
            color,
            inset,
        } => {
            head(out, SHADOW, if inset.is_some() { INSET } else { 0 });
            numbers.rect(out, shape);
            put_fixes(out, radii);
            out.put_u16(sigma.0);
            color.put(out);
            if let Some(inset) = inset {
                numbers.rect(out, inset.rect);
                put_fixes(out, inset.radii);
            }
        }
        Paint::Path {
            path,
            x,
            y,
            background,
        } => {
            head(out, PATH, 0);
            out.put_u32(path);
            numbers.position(out, x);
            numbers.position(out, y);
            put_background(out, &background);
        }
        Paint::Line {
            x,
            y,
            width,
            thickness,
            color,
            wavy,
        } => {
            head(out, LINE, if wavy { WAVY } else { 0 });
            numbers.position(out, x);
            numbers.position(out, y);
            numbers.size(out, width);
            out.put_u16(thickness);
            color.put(out);
        }
        Paint::Mask {
            tile,
            rect,
            color,
            matrix,
        } => {
            let own_size = resources.tile(tile).is_some_and(|tile| {
                (u32::from(tile.width()), u32::from(tile.height())) == (rect.w, rect.h)
            });
            let sized = if own_size { 0 } else { SIZED };
            head(out, MASK, sized | if matrix.is_some() { MATRIX } else { 0 });
            out.put_u32(tile);
            numbers.position(out, rect.x);
            numbers.position(out, rect.y);
            color.put(out);
            if !own_size {
                numbers.size(out, rect.w);
                numbers.size(out, rect.h);
            }
            if let Some(matrix) = matrix {
                for value in matrix.linear.iter().chain(&matrix.translation) {
                    out.put_f32(*value);
                }
            }
        }
        Paint::Image {
            tile,
            rect,
            source,
            radii,
            opacity,
            gray,
        } => {
            let round = radii != [Fix::ZERO; 4];
            head(
                out,
                IMAGE,
                if gray { GRAY } else { 0 }
                    | if source.is_some() { SOURCE } else { 0 }
                    | if round { ROUND } else { 0 },
            );
            out.put_u32(tile);
            numbers.rect(out, rect);
            out.put_u8(opacity);
            if let Some(source) = source {
                source.put(out);
            }
            if round {
                put_fixes(out, radii);
            }
        }
        Paint::Hole { rect, color, id } => {
            head(out, HOLE, 0);
            numbers.rect(out, rect);
            color.put(out);
            out.put_u32(id);
        }
    }
    debug_assert!(out.len() - start <= MAX_OP_BYTES);
    coordinates.fits
}

/// The longest operation, a wide quad with a gradient: 4 + 16 + 22 + 4 + 8 + 8.
pub(crate) const MAX_OP_BYTES: usize = 62;

/// Reads and checks one operation.
pub(crate) fn read_op(
    reader: &mut Reader<'_>,
    masks: &[Area],
    resources: &impl Resources,
) -> Result<(Op, u16)> {
    let (kind, flags) = (reader.u8()?, reader.u8()?);
    let mask = reader.u16()?;
    let clip = *masks.get(usize::from(mask)).ok_or(Error::Missing {
        what: "mask",
        id: mask.into(),
    })?;
    let known = match kind {
        FILL | PATH | HOLE => 0,
        QUAD | SHADOW | LINE => 1,
        MASK => SIZED | MATRIX,
        IMAGE => GRAY | SOURCE | ROUND,
        _ => {
            return Err(Error::Unknown {
                what: "operation",
                value: kind.into(),
            });
        }
    };
    if flags & !(known | GROUP | WIDE) != 0 {
        return Err(Error::Unknown {
            what: "operation flags",
            value: flags.into(),
        });
    }
    let has = |flag: u8| flags & flag != 0;
    let numbers = Coordinates {
        wide: has(WIDE),
        fits: true,
    };
    let paint = match kind {
        FILL => Paint::Fill {
            rect: numbers.read_rect(reader)?,
            color: Rgba::read(reader)?,
        },
        QUAD => Paint::Quad {
            rect: numbers.read_rect(reader)?,
            background: read_background(reader)?,
            border: Rgba::read(reader)?,
            radii: read_fixes(reader)?,
            widths: read_fixes(reader)?,
            dashed: has(DASHED),
        },
        SHADOW => Paint::Shadow {
            shape: numbers.read_rect(reader)?,
            radii: read_fixes(reader)?,
            sigma: Fix(reader.u16()?),
            color: Rgba::read(reader)?,
            inset: if has(INSET) {
                Some(Inset {
                    rect: numbers.read_rect(reader)?,
                    radii: read_fixes(reader)?,
                })
            } else {
                None
            },
        },
        PATH => Paint::Path {
            path: reader.u32()?,
            x: numbers.read_position(reader)?,
            y: numbers.read_position(reader)?,
            background: read_background(reader)?,
        },
        LINE => Paint::Line {
            x: numbers.read_position(reader)?,
            y: numbers.read_position(reader)?,
            width: numbers.read_size(reader)?,
            thickness: reader.u16()?,
            color: Rgba::read(reader)?,
            wavy: has(WAVY),
        },
        MASK => read_mask(reader, numbers, flags, resources)?,
        IMAGE => Paint::Image {
            tile: reader.u32()?,
            rect: numbers.read_rect(reader)?,
            opacity: reader.u8()?,
            source: if has(SOURCE) {
                Some(Area::read(reader)?)
            } else {
                None
            },
            radii: if has(ROUND) {
                read_fixes(reader)?
            } else {
                [Fix::ZERO; 4]
            },
            gray: has(GRAY),
        },
        _ => Paint::Hole {
            rect: numbers.read_rect(reader)?,
            color: Rgba::read(reader)?,
            id: reader.u32()?,
        },
    };
    paint.check(resources)?;
    let op = Op {
        clip,
        group: has(GROUP),
        paint,
    };
    Ok((op, mask))
}

fn read_mask(
    reader: &mut Reader<'_>,
    numbers: Coordinates,
    flags: u8,
    resources: &impl Resources,
) -> Result<Paint> {
    let tile = reader.u32()?;
    let (x, y) = (
        numbers.read_position(reader)?,
        numbers.read_position(reader)?,
    );
    let color = Rgba::read(reader)?;
    let (w, h) = if flags & SIZED != 0 {
        (numbers.read_size(reader)?, numbers.read_size(reader)?)
    } else {
        resources
            .tile(tile)
            .map(|tile| (tile.width().into(), tile.height().into()))
            .ok_or(Error::Missing {
                what: "tile",
                id: tile,
            })?
    };
    let matrix = if flags & MATRIX != 0 {
        Some(Matrix {
            linear: [reader.f32()?, reader.f32()?, reader.f32()?, reader.f32()?],
            translation: [reader.f32()?, reader.f32()?],
        })
    } else {
        None
    };
    Ok(Paint::Mask {
        tile,
        rect: Rect { x, y, w, h },
        color,
        matrix,
    })
}

/// Positions and sizes in 16 or 32 bits.
#[derive(Clone, Copy)]
struct Coordinates {
    wide: bool,
    /// Cleared when a value does not fit into 16 bits.
    fits: bool,
}

impl Coordinates {
    fn position(&mut self, out: &mut Vec<u8>, value: i32) {
        if self.wide {
            out.put_i32(value);
        } else {
            let short = i16::try_from(value);
            self.fits &= short.is_ok();
            out.put_i16(short.unwrap_or(0));
        }
    }

    fn size(&mut self, out: &mut Vec<u8>, value: u32) {
        if self.wide {
            out.put_u32(value);
        } else {
            let short = u16::try_from(value);
            self.fits &= short.is_ok();
            out.put_u16(short.unwrap_or(0));
        }
    }

    fn rect(&mut self, out: &mut Vec<u8>, rect: Rect) {
        self.position(out, rect.x);
        self.position(out, rect.y);
        self.size(out, rect.w);
        self.size(out, rect.h);
    }

    fn read_position(self, reader: &mut Reader<'_>) -> Result<i32> {
        if self.wide {
            reader.i32()
        } else {
            reader.i16().map(i32::from)
        }
    }

    fn read_size(self, reader: &mut Reader<'_>) -> Result<u32> {
        if self.wide {
            reader.u32()
        } else {
            reader.u16().map(u32::from)
        }
    }

    fn read_rect(self, reader: &mut Reader<'_>) -> Result<Rect> {
        Ok(Rect {
            x: self.read_position(reader)?,
            y: self.read_position(reader)?,
            w: self.read_size(reader)?,
            h: self.read_size(reader)?,
        })
    }
}

fn put_fixes(out: &mut Vec<u8>, values: [Fix; 4]) {
    for value in values {
        out.put_u16(value.0);
    }
}

fn read_fixes(reader: &mut Reader<'_>) -> Result<[Fix; 4]> {
    Ok([
        Fix(reader.u16()?),
        Fix(reader.u16()?),
        Fix(reader.u16()?),
        Fix(reader.u16()?),
    ])
}

fn put_background(out: &mut Vec<u8>, background: &Background) {
    match *background {
        Background::Solid(color) => {
            out.put_u8(SOLID);
            color.put(out);
        }
        Background::Linear {
            oklab,
            angle,
            stops,
        } => {
            out.put(&[LINEAR, oklab.into()]);
            out.put_f32(angle);
            for stop in stops {
                stop.color.put(out);
                out.put_f32(stop.at);
            }
        }
        Background::Slash {
            color,
            width,
            interval,
        } => {
            out.put_u8(SLASH);
            color.put(out);
            out.put_f32(width);
            out.put_f32(interval);
        }
        Background::Checker { color, cell } => {
            out.put_u8(CHECKER);
            color.put(out);
            out.put_f32(cell);
        }
    }
}

fn read_background(reader: &mut Reader<'_>) -> Result<Background> {
    let stop = |reader: &mut Reader<'_>| -> Result<Stop> {
        Ok(Stop {
            color: Rgba::read(reader)?,
            at: reader.f32()?,
        })
    };
    Ok(match reader.u8()? {
        SOLID => Background::Solid(Rgba::read(reader)?),
        LINEAR => Background::Linear {
            oklab: match reader.u8()? {
                0 => false,
                1 => true,
                value => {
                    return Err(Error::Unknown {
                        what: "gradient space",
                        value: value.into(),
                    });
                }
            },
            angle: reader.f32()?,
            stops: [stop(reader)?, stop(reader)?],
        },
        SLASH => Background::Slash {
            color: Rgba::read(reader)?,
            width: reader.f32()?,
            interval: reader.f32()?,
        },
        CHECKER => Background::Checker {
            color: Rgba::read(reader)?,
            cell: reader.f32()?,
        },
        value => {
            return Err(Error::Unknown {
                what: "background",
                value: value.into(),
            });
        }
    })
}
