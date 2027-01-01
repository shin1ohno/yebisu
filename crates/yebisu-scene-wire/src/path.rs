//! `PATH`: closed outlines of lines and quadratic curves, sent once by id. One
//! or more of:
//!
//! ```text
//! u32 id, u8 fill rule (0 non-zero, 1 even-odd), 4 f32 box (x, y, width, height)
//! u16 contours, each: f32 x, y, u16 segments, each: 0 LINE  f32 x, y
//!                                                   1 CURVE f32 control x, y, x, y
//! ```

use std::hash::{Hash, Hasher};

use crate::{
    Error, Result,
    bytes::{Put, Reader},
    error::{at_most, within},
    geometry::Rect,
    limits::{MAX_PATH_CONTOURS, MAX_PATH_COORDINATE, MAX_PATH_SEGMENTS, MAX_PATHS},
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Segment {
    Line { to: [f32; 2] },
    Curve { control: [f32; 2], to: [f32; 2] },
}

/// Starts at `start` and closes with a straight line if it does not end there.
#[derive(Clone, Debug, PartialEq)]
pub struct Contour {
    pub start: [f32; 2],
    pub segments: Vec<Segment>,
}

/// A filled outline. Coordinates are device pixels relative to the origin that
/// [`Paint::Path`](crate::Paint::Path) gives. Always within the limits.
#[derive(Clone, Debug, PartialEq)]
pub struct PathShape {
    even_odd: bool,
    bounds: [f32; 4],
    contours: Vec<Contour>,
    /// Left, top, right and bottom of everything in it. `bounds` is only what
    /// the host says.
    reach: [f32; 4],
    segments: usize,
}

impl PathShape {
    /// `bounds` is `x, y, width, height`: the box a gradient runs over. A
    /// path above the limits is better sent as a coverage tile.
    pub fn new(even_odd: bool, bounds: [f32; 4], contours: Vec<Contour>) -> Result<Self> {
        at_most("path contours", contours.len(), MAX_PATH_CONTOURS)?;
        let segments = contours.iter().map(|contour| contour.segments.len()).sum();
        at_most("path segments", segments, MAX_PATH_SEGMENTS)?;
        let [x, y, w, h] = bounds;
        check_point([x, y])?;
        for side in [w, h] {
            within("path size", side, 0.0, 2.0 * MAX_PATH_COORDINATE)?;
        }
        let mut reach = [x, y, x + w, y + h];
        let mut visit = |point: [f32; 2]| {
            check_point(point)?;
            let ([left, top, right, bottom], [x, y]) = (reach, point);
            reach = [left.min(x), top.min(y), right.max(x), bottom.max(y)];
            Ok::<(), Error>(())
        };
        for contour in &contours {
            visit(contour.start)?;
            for segment in &contour.segments {
                match *segment {
                    Segment::Line { to } => visit(to)?,
                    Segment::Curve { control, to } => {
                        visit(control)?;
                        visit(to)?;
                    }
                }
            }
        }
        Ok(Self {
            even_odd,
            bounds,
            contours,
            reach,
            segments,
        })
    }

    /// The fill rule: even-odd, or non-zero.
    pub fn even_odd(&self) -> bool {
        self.even_odd
    }

    /// `x, y, width, height`.
    pub fn bounds(&self) -> [f32; 4] {
        self.bounds
    }

    pub fn contours(&self) -> &[Contour] {
        &self.contours
    }

    pub fn segment_count(&self) -> usize {
        self.segments
    }

    /// Every pixel it can touch when it is painted at this place.
    pub(crate) fn extent(&self, x: i32, y: i32) -> Option<Rect> {
        let [left, top, right, bottom] = self.reach;
        let low = [left, top].map(|edge| edge.floor() as i32);
        let high = [right, bottom].map(|edge| edge.ceil() as i32);
        Rect::from_edges(low[0], low[1], high[0], high[1]).moved(x, y)
    }
}

/// Every float is finite, so equality is an equivalence.
impl Eq for PathShape {}

/// By bits: `-0.0` and `0.0` are equal but hash apart, which only costs a
/// second copy of a shape.
impl Hash for PathShape {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let mut point = |point: [f32; 2]| point.map(f32::to_bits).hash(state);
        for contour in &self.contours {
            point(contour.start);
            for segment in &contour.segments {
                match *segment {
                    Segment::Line { to } => point(to),
                    Segment::Curve { control, to } => {
                        point(control);
                        point(to);
                    }
                }
            }
        }
        self.even_odd.hash(state);
        self.bounds.map(f32::to_bits).hash(state);
    }
}

fn check_point(point: [f32; 2]) -> Result<()> {
    for value in point {
        within(
            "path coordinate",
            value,
            -MAX_PATH_COORDINATE,
            MAX_PATH_COORDINATE,
        )?;
    }
    Ok(())
}

const LINE: u8 = 0;
const CURVE: u8 = 1;

/// The most bytes [`put_path`] appends.
pub(crate) fn path_bytes(shape: &PathShape) -> usize {
    23 + shape.contours.len() * 10 + shape.segment_count() * 17
}

/// Appends one entry; a `PATH` body is one or more of them.
pub(crate) fn put_path(out: &mut Vec<u8>, id: u32, shape: &PathShape) {
    let count = |count: usize| u16::try_from(count).unwrap_or(u16::MAX);
    let put_point = |out: &mut Vec<u8>, [x, y]: [f32; 2]| {
        out.put_f32(x);
        out.put_f32(y);
    };
    out.put_u32(id);
    out.put_u8(shape.even_odd.into());
    for value in shape.bounds {
        out.put_f32(value);
    }
    out.put_u16(count(shape.contours.len()));
    for contour in &shape.contours {
        put_point(out, contour.start);
        out.put_u16(count(contour.segments.len()));
        for segment in &contour.segments {
            match *segment {
                Segment::Line { to } => {
                    out.put_u8(LINE);
                    put_point(out, to);
                }
                Segment::Curve { control, to } => {
                    out.put_u8(CURVE);
                    put_point(out, control);
                    put_point(out, to);
                }
            }
        }
    }
}

pub(crate) fn read_paths(body: &[u8]) -> Result<Vec<(u32, PathShape)>> {
    let mut reader = Reader::new(body);
    let mut paths = Vec::new();
    loop {
        at_most("paths", paths.len() + 1, MAX_PATHS)?;
        paths.push(read_path(&mut reader)?);
        if reader.is_empty() {
            return Ok(paths);
        }
    }
}

fn read_path(reader: &mut Reader<'_>) -> Result<(u32, PathShape)> {
    let id = reader.u32()?;
    let even_odd = match reader.u8()? {
        0 => false,
        1 => true,
        value => {
            return Err(Error::Unknown {
                what: "fill rule",
                value: value.into(),
            });
        }
    };
    let bounds = [reader.f32()?, reader.f32()?, reader.f32()?, reader.f32()?];
    let contour_count = usize::from(reader.u16()?);
    at_most("path contours", contour_count, MAX_PATH_CONTOURS)?;
    let mut contours = Vec::new();
    let mut total = 0;
    for _ in 0..contour_count {
        let start = [reader.f32()?, reader.f32()?];
        let count = usize::from(reader.u16()?);
        total += count;
        at_most("path segments", total, MAX_PATH_SEGMENTS)?;
        let mut segments = Vec::new();
        for _ in 0..count {
            segments.push(match reader.u8()? {
                LINE => Segment::Line {
                    to: [reader.f32()?, reader.f32()?],
                },
                CURVE => Segment::Curve {
                    control: [reader.f32()?, reader.f32()?],
                    to: [reader.f32()?, reader.f32()?],
                },
                value => {
                    return Err(Error::Unknown {
                        what: "path segment",
                        value: value.into(),
                    });
                }
            });
        }
        contours.push(Contour { start, segments });
    }
    Ok((id, PathShape::new(even_odd, bounds, contours)?))
}
