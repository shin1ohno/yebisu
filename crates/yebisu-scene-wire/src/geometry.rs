//! Device-pixel geometry and colour.

use crate::{
    Error, Result,
    bytes::{Put, Reader},
    error::within,
    limits::{
        MAX_COORDINATE, MAX_MATRIX, MAX_SCALE, MAX_TRANSLATION, MAX_WINDOW_SIDE, MIN_DETERMINANT,
        MIN_SCALE,
    },
};

/// What the client shows: size in device pixels, and device pixels per point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    pub width: u16,
    pub height: u16,
    pub scale: f32,
}

impl Viewport {
    pub fn check(self) -> Result<()> {
        let side = |side: u16| (1..=MAX_WINDOW_SIDE).contains(&side);
        if !side(self.width) || !side(self.height) {
            return Err(Error::Range("window size"));
        }
        within("scale", self.scale, MIN_SCALE, MAX_SCALE)
    }
}

/// A rectangle of whole device pixels inside its window: clips and notes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Area {
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
}

impl Area {
    /// The whole window.
    pub fn window(width: u16, height: u16) -> Self {
        Self {
            x: 0,
            y: 0,
            w: width,
            h: height,
        }
    }

    /// The pixels whose centres are inside these edges: the rasterizer's rule
    /// `ceil(v - 0.5)`. Limited to the window; NaN counts as 0.
    pub fn snapped(edges: [f32; 4], window: Self) -> Self {
        let [left, top, right, bottom] = edges.map(|edge| (edge - 0.5).ceil() as i32);
        window.crop(Rect::from_edges(left, top, right, bottom))
    }

    pub fn is_empty(self) -> bool {
        self.w == 0 || self.h == 0
    }

    pub fn rect(self) -> Rect {
        Rect {
            x: self.x.into(),
            y: self.y.into(),
            w: self.w.into(),
            h: self.h.into(),
        }
    }

    /// The part of `self` inside `rect`; empty areas are all zero.
    pub fn crop(self, rect: Rect) -> Self {
        let own = self.rect();
        let side = |value: i64| u16::try_from(value).unwrap_or(0);
        let left = i64::from(own.x.max(rect.x));
        let top = i64::from(own.y.max(rect.y));
        let width = own.right().min(rect.right()) - left;
        let height = own.bottom().min(rect.bottom()) - top;
        if width <= 0 || height <= 0 {
            return Self::default();
        }
        Self {
            x: side(left),
            y: side(top),
            w: side(width),
            h: side(height),
        }
    }

    /// `self` with its edges moved into the window; it may be a line or a
    /// point, and keeps its place.
    pub(crate) fn clamped(self, window: Self) -> Self {
        let (x, y) = (self.x.min(window.w), self.y.min(window.h));
        Self {
            x,
            y,
            w: self.w.min(window.w - x),
            h: self.h.min(window.h - y),
        }
    }

    pub(crate) fn pixels(self) -> u64 {
        u64::from(self.w) * u64::from(self.h)
    }

    pub(crate) fn check_inside(self, window: Self) -> Result<()> {
        let (own, window) = (self.rect(), window.rect());
        if own.right() <= window.right() && own.bottom() <= window.bottom() {
            return Ok(());
        }
        Err(Error::Range("rectangle in the window"))
    }

    pub(crate) fn put(self, out: &mut Vec<u8>) {
        for value in [self.x, self.y, self.w, self.h] {
            out.put_u16(value);
        }
    }

    /// Not yet known to be inside the window.
    pub(crate) fn read(reader: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            x: reader.u16()?,
            y: reader.u16()?,
            w: reader.u16()?,
            h: reader.u16()?,
        })
    }
}

/// A rectangle of whole device pixels that may reach far outside the window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

impl Rect {
    /// Empty when the edges are crossed.
    pub fn from_edges(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        let side = |low: i32, high: i32| {
            u32::try_from(i64::from(high) - i64::from(low)).unwrap_or_default()
        };
        Self {
            x: left,
            y: top,
            w: side(left, right),
            h: side(top, bottom),
        }
    }

    pub fn right(self) -> i64 {
        i64::from(self.x) + i64::from(self.w)
    }

    pub fn bottom(self) -> i64 {
        i64::from(self.y) + i64::from(self.h)
    }

    pub fn is_empty(self) -> bool {
        self.w == 0 || self.h == 0
    }

    /// Whether every pixel of `self` is a pixel of `other`.
    pub fn is_inside(self, other: Self) -> bool {
        self.x >= other.x
            && self.y >= other.y
            && self.right() <= other.right()
            && self.bottom() <= other.bottom()
    }

    /// The same size somewhere else; `None` outside the coordinate range.
    pub(crate) fn moved(self, dx: i32, dy: i32) -> Option<Self> {
        let moved = Self {
            x: self.x.checked_add(dx)?,
            y: self.y.checked_add(dy)?,
            ..self
        };
        moved.check().ok().map(|()| moved)
    }

    /// Grown on every side.
    pub(crate) fn outset(self, by: u32) -> Self {
        let (by_signed, twice) = (i32::try_from(by).unwrap_or(i32::MAX), by.saturating_mul(2));
        Self {
            x: self.x.saturating_sub(by_signed),
            y: self.y.saturating_sub(by_signed),
            w: self.w.saturating_add(twice),
            h: self.h.saturating_add(twice),
        }
    }

    pub(crate) fn check(self) -> Result<()> {
        let low = |edge: i32| edge >= -MAX_COORDINATE;
        let high = |edge: i64| edge <= i64::from(MAX_COORDINATE);
        if low(self.x) && low(self.y) && high(self.right()) && high(self.bottom()) {
            return Ok(());
        }
        Err(Error::Range("rectangle"))
    }
}

/// A length from 0 to 4095.9375 device pixels in steps of 1/16.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Fix(pub u16);

impl Fix {
    pub const ZERO: Self = Self(0);

    /// The nearest step; out of range values stop at the ends, NaN is 0.
    pub fn from_px(value: f32) -> Self {
        Self((value * 16.0).round() as u16)
    }

    pub fn px(self) -> f32 {
        f32::from(self.0) / 16.0
    }
}

/// Straight alpha, sRGB-encoded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    /// From channels of 0 to 1.
    pub fn from_unit([r, g, b, a]: [f32; 4]) -> Self {
        let byte = |channel: f32| (channel * 255.0).round() as u8;
        Self::new(byte(r), byte(g), byte(b), byte(a))
    }

    pub(crate) fn put(self, out: &mut Vec<u8>) {
        out.put(&[self.r, self.g, self.b, self.a]);
    }

    pub(crate) fn read(reader: &mut Reader<'_>) -> Result<Self> {
        Ok(Self::new(
            reader.u8()?,
            reader.u8()?,
            reader.u8()?,
            reader.u8()?,
        ))
    }
}

/// A transformation about the top-left corner `o` of the operation's own
/// rectangle: `p' = o + linear * (p - o) + translation`. Relative, so that a
/// moved operation keeps its matrix.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Matrix {
    /// Row major: `[xx, xy, yx, yy]`.
    pub linear: [f32; 4],
    pub translation: [f32; 2],
}

impl Matrix {
    /// From GPUI's form, `p' = linear * p + translation` in window pixels.
    pub fn from_window(linear: [f32; 4], translation: [f32; 2], origin: [i32; 2]) -> Self {
        let [fixed_x, fixed_y] = fixed_point_shift(linear, origin);
        let [x, y] = translation;
        Self {
            linear,
            translation: [
                (f64::from(x) - fixed_x) as f32,
                (f64::from(y) - fixed_y) as f32,
            ],
        }
    }

    /// The translation of GPUI's form for an operation at `origin`.
    pub fn window_translation(&self, origin: [i32; 2]) -> [f32; 2] {
        let [fixed_x, fixed_y] = fixed_point_shift(self.linear, origin);
        let [x, y] = self.translation;
        [
            (f64::from(x) + fixed_x) as f32,
            (f64::from(y) + fixed_y) as f32,
        ]
    }

    /// The smallest upright rectangle around `rect` as this turns it.
    pub(crate) fn extent(&self, rect: Rect) -> Rect {
        let [xx, xy, yx, yy] = self.linear.map(f64::from);
        let [x, y] = self.translation.map(f64::from);
        let (w, h) = (f64::from(rect.w), f64::from(rect.h));
        let edges = |origin: i32, shift: f64, by_width: f64, by_height: f64| {
            let low = by_width.min(0.0) + by_height.min(0.0);
            let high = by_width.max(0.0) + by_height.max(0.0);
            let start = f64::from(origin) + shift;
            ((start + low).floor() as i32, (start + high).ceil() as i32)
        };
        let (left, right) = edges(rect.x, x, xx * w, xy * h);
        let (top, bottom) = edges(rect.y, y, yx * w, yy * h);
        Rect::from_edges(left, top, right, bottom)
    }

    pub(crate) fn check(&self) -> Result<()> {
        for value in self.linear {
            within("matrix", value, -MAX_MATRIX, MAX_MATRIX)?;
        }
        for value in self.translation {
            within("matrix", value, -MAX_TRANSLATION, MAX_TRANSLATION)?;
        }
        let [xx, xy, yx, yy] = self.linear;
        if (xx * yy - xy * yx).abs() < MIN_DETERMINANT {
            return Err(Error::Range("matrix"));
        }
        Ok(())
    }
}

/// `origin - linear * origin`: where the linear part alone would shift the origin from.
fn fixed_point_shift([xx, xy, yx, yy]: [f32; 4], origin: [i32; 2]) -> [f64; 2] {
    let [x, y] = origin.map(f64::from);
    [
        x - (f64::from(xx) * x + f64::from(xy) * y),
        y - (f64::from(yx) * x + f64::from(yy) * y),
    ]
}
