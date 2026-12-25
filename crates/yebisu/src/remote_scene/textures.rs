//! What the painter keeps between pictures: textures and built outlines.
//!
//! GPUI 0.3.12 has no public way to paint a tinted mask from pixels. So a mask
//! becomes one small picture per colour, with the colour in its RGB and the
//! coverage times the colour's alpha in its alpha. That is exact, needs no
//! filtering, and unlike an SVG sprite it can be let go of again
//! (`Window::drop_image`). A turned mask is sampled here as the sprite shader
//! would, into a picture of its own.
use gpui::{
    FillOptions, FillRule, Path, PathBuilder, PathStyle, Pixels, RenderImage, Window, point, px,
};
use image::{Frame, RgbaImage};
use std::sync::Arc;
use yebisu_scene_client::Textures;
use yebisu_scene_wire::{Area, Matrix, PathShape, Rect, Rgba, Segment, Tile, TileFormat};

/// Bytes of all textures, what is on the screen included.
const TEXTURE_BYTES: usize = 96 * 1024 * 1024;
/// The part of them for turned masks. A spinner needs a new one for every
/// picture and never an old one again.
const TURNED_PART: usize = 8;
/// Segments of all built outlines.
const PATH_SEGMENTS: usize = 65_536;
/// Segments one picture may have built on the UI thread; the rest of its
/// outlines come with the next one.
const SEGMENTS_PER_PICTURE: usize = 16_384;
/// Pixels one picture may sample for turned masks.
const POSED_PER_PICTURE: usize = 2 * 1024 * 1024;
/// A turned mask this small is sampled whole, so scrolling does not change it.
const POSED_WHOLE: usize = 256 * 256;

/// Ids start over with every epoch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct TileKey {
    epoch: u32,
    tile: u32,
    look: Look,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Look {
    Tinted(Rgba),
    Posed {
        color: Rgba,
        size: [u32; 2],
        /// The bits of the matrix.
        matrix: [u32; 6],
        part: Rect,
    },
    Picture {
        opacity: u8,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct PathKey {
    epoch: u32,
    path: u32,
    /// The bits of the points per device pixel.
    unit: u32,
}

/// A built outline around its own origin; `None` when it could not be built.
type Outline = Option<Arc<Path<Pixels>>>;

pub(crate) struct Store {
    images: Textures<TileKey, Arc<RenderImage>>,
    turned: Textures<TileKey, Arc<RenderImage>>,
    outlines: Textures<PathKey, Outline>,
    /// What this picture has left to spend.
    segments: usize,
    posed: usize,
    /// Epochs of the last picture.
    epochs: Vec<u32>,
    /// An outline was put off to the next picture.
    unfinished: bool,
}

impl Default for Store {
    fn default() -> Self {
        Self::with_budget(TEXTURE_BYTES)
    }
}

/// A turned mask: the picture, and where it goes relative to the operation's
/// own corner.
pub(super) struct Posed {
    pub(super) image: Arc<RenderImage>,
    pub(super) part: Rect,
}

impl Store {
    pub(super) fn with_budget(bytes: usize) -> Self {
        Self {
            images: Textures::new(bytes - bytes / TURNED_PART),
            turned: Textures::new(bytes / TURNED_PART),
            outlines: Textures::new(PATH_SEGMENTS),
            segments: 0,
            posed: 0,
            epochs: Vec::new(),
            unfinished: false,
        }
    }

    /// Call before the windows of one picture are painted. What belongs to
    /// other epochs can never be asked for again.
    pub(super) fn next_picture(&mut self, epochs: Vec<u32>) {
        self.images.next_picture();
        self.turned.next_picture();
        self.outlines.next_picture();
        self.segments = SEGMENTS_PER_PICTURE;
        self.posed = POSED_PER_PICTURE;
        self.unfinished = false;
        if self.epochs != epochs {
            self.images.retain(|key| epochs.contains(&key.epoch));
            self.turned.retain(|key| epochs.contains(&key.epoch));
            self.outlines.retain(|key| epochs.contains(&key.epoch));
            self.epochs = epochs;
        }
    }

    /// Releases what is no longer held. Returns whether another picture is
    /// needed to finish this one.
    pub(super) fn end_picture(&mut self, window: &mut Window) -> bool {
        self.release(window);
        std::mem::take(&mut self.unfinished)
    }

    /// Lets go of everything; the surface closes.
    pub(super) fn clear(&mut self, window: &mut Window) {
        self.images.retain(|_| false);
        self.turned.retain(|_| false);
        self.outlines.retain(|_| false);
        self.epochs.clear();
        self.release(window);
    }

    fn release(&mut self, window: &mut Window) {
        let turned = self.turned.take_evicted();
        for image in self.images.take_evicted().into_iter().chain(turned) {
            // The atlas has nothing to report for a removal.
            let _removed = window.drop_image(image);
        }
        drop(self.outlines.take_evicted());
    }

    pub(crate) fn len(&self) -> usize {
        self.images.len() + self.turned.len()
    }

    pub(crate) fn bytes(&self) -> usize {
        self.images.bytes() + self.turned.bytes()
    }

    /// The mask in one colour.
    pub(super) fn mask(
        &mut self,
        epoch: u32,
        id: u32,
        tile: &Tile,
        color: Rgba,
    ) -> Option<Arc<RenderImage>> {
        let look = Look::Tinted(color);
        let size = [u32::from(tile.width()), u32::from(tile.height())];
        self.image(epoch, id, look, size, || tinted(tile.bytes(), color))
    }

    /// A picture, its opacity multiplied into the pixels: GPUI keeps that of
    /// `paint_image` for itself.
    pub(super) fn picture(
        &mut self,
        epoch: u32,
        id: u32,
        tile: &Tile,
        opacity: u8,
    ) -> Option<Arc<RenderImage>> {
        let look = Look::Picture { opacity };
        let size = [u32::from(tile.width()), u32::from(tile.height())];
        self.image(epoch, id, look, size, || {
            let mut bytes = tile.bytes().to_vec();
            if opacity < u8::MAX {
                for [.., alpha] in bytes.as_chunks_mut::<4>().0 {
                    *alpha = scaled(*alpha, opacity);
                }
            }
            bytes
        })
    }

    /// The mask of an operation at `rect` after `matrix`, as far as it can be
    /// seen through `clip`.
    pub(super) fn posed(
        &mut self,
        epoch: u32,
        id: u32,
        tile: &Tile,
        color: Rgba,
        (rect, matrix, clip): (Rect, &Matrix, Area),
    ) -> Option<Posed> {
        let own = pose_box(rect, matrix);
        let clip = clip.rect();
        let seen = Rect {
            x: clip.x.saturating_sub(rect.x),
            y: clip.y.saturating_sub(rect.y),
            ..clip
        };
        let part = if pixels(own) <= POSED_WHOLE {
            own
        } else {
            crop(own, seen)
        };
        let cost = pixels(part);
        if cost == 0 || !tile_is_mask(tile) {
            return None;
        }
        let ([xx, xy, yx, yy], [x, y]) = (matrix.linear, matrix.translation);
        let look = Look::Posed {
            color,
            size: [rect.w, rect.h],
            matrix: [xx, xy, yx, yy, x, y].map(f32::to_bits),
            part,
        };
        let key = TileKey {
            epoch,
            tile: id,
            look,
        };
        if !self.turned.contains(&key) {
            self.posed = self.posed.checked_sub(cost)?;
        }
        let image = self.turned.get_or_make(key, cost * 4, || {
            texture([part.w, part.h], sample(tile, color, rect, matrix, part))
        })?;
        Some(Posed {
            image: image.clone(),
            part,
        })
    }

    fn image(
        &mut self,
        epoch: u32,
        tile: u32,
        look: Look,
        size: [u32; 2],
        bytes: impl FnOnce() -> Vec<u8>,
    ) -> Option<Arc<RenderImage>> {
        let key = TileKey { epoch, tile, look };
        let cost = size[0] as usize * size[1] as usize * 4;
        self.images
            .get_or_make(key, cost, || texture(size, bytes()))
            .cloned()
    }

    /// The outline in points, around its own origin.
    pub(super) fn outline(
        &mut self,
        epoch: u32,
        path: u32,
        shape: &PathShape,
        unit: f32,
    ) -> Option<Arc<Path<Pixels>>> {
        let cost = shape.segment_count().max(1);
        let key = PathKey {
            epoch,
            path,
            unit: unit.to_bits(),
        };
        if !self.outlines.contains(&key) {
            let Some(left) = self.segments.checked_sub(cost) else {
                self.unfinished = true;
                return None;
            };
            self.segments = left;
        }
        let build = || build(shape, unit).map(Arc::new);
        self.outlines.get_or_make(key, cost, build)?.clone()
    }
}

fn tile_is_mask(tile: &Tile) -> bool {
    tile.format() == TileFormat::Coverage
}

/// BGRA with straight alpha, as `RenderImage` wants it.
fn texture([width, height]: [u32; 2], bytes: Vec<u8>) -> Arc<RenderImage> {
    let pixels = RgbaImage::from_raw(width, height, bytes)
        .unwrap_or_else(|| RgbaImage::new(width.max(1), height.max(1)));
    Arc::new(RenderImage::new(vec![Frame::new(pixels)]))
}

/// `a * b / 255`, to the nearest.
fn scaled(a: u8, b: u8) -> u8 {
    let product = u32::from(a) * u32::from(b) + 127;
    (product / 255) as u8
}

pub(super) fn tinted(mask: &[u8], color: Rgba) -> Vec<u8> {
    let mut out = Vec::with_capacity(mask.len() * 4);
    for coverage in mask {
        out.extend_from_slice(&[color.b, color.g, color.r, scaled(*coverage, color.a)]);
    }
    out
}

fn pixels(rect: Rect) -> usize {
    (rect.w as usize).saturating_mul(rect.h as usize)
}

fn crop(a: Rect, b: Rect) -> Rect {
    let edge = |value: i64| value.clamp(i32::MIN.into(), i32::MAX.into()) as i32;
    Rect::from_edges(
        a.x.max(b.x),
        a.y.max(b.y),
        edge(a.right().min(b.right())),
        edge(a.bottom().min(b.bottom())),
    )
}

/// The whole pixels around a turned rectangle, relative to its own corner.
fn pose_box(rect: Rect, matrix: &Matrix) -> Rect {
    let [xx, xy, yx, yy] = matrix.linear;
    let [tx, ty] = matrix.translation;
    let (w, h) = (rect.w as f32, rect.h as f32);
    let corners = [[0.0, 0.0], [w, 0.0], [0.0, h], [w, h]];
    let x = corners.map(|[x, y]| xx * x + xy * y + tx);
    let y = corners.map(|[x, y]| yx * x + yy * y + ty);
    let low = |values: [f32; 4]| values.into_iter().fold(f32::MAX, f32::min).floor() as i32;
    let high = |values: [f32; 4]| values.into_iter().fold(f32::MIN, f32::max).ceil() as i32;
    Rect::from_edges(low(x), low(y), high(x), high(y))
}

/// The pixels of `part` as GPUI's sprite shader makes them: a pixel is painted
/// when its centre is inside the turned rectangle, and reads the mask there
/// with a linear filter.
fn sample(tile: &Tile, color: Rgba, rect: Rect, matrix: &Matrix, part: Rect) -> Vec<u8> {
    let [xx, xy, yx, yy] = matrix.linear.map(f64::from);
    let [tx, ty] = matrix.translation.map(f64::from);
    // The wire refuses a matrix without an inverse.
    let determinant = xx * yy - xy * yx;
    let (w, h) = (f64::from(rect.w), f64::from(rect.h));
    let (columns, rows) = (usize::from(tile.width()), usize::from(tile.height()));
    let texel = |column: i64, row: i64| {
        let column = column.clamp(0, columns as i64 - 1) as usize;
        let row = row.clamp(0, rows as i64 - 1) as usize;
        f64::from(
            tile.bytes()
                .get(row * columns + column)
                .copied()
                .unwrap_or(0),
        )
    };
    let mut out = Vec::with_capacity(pixels(part) * 4);
    for j in 0..part.h {
        for i in 0..part.w {
            let x = f64::from(part.x) + f64::from(i) + 0.5 - tx;
            let y = f64::from(part.y) + f64::from(j) + 0.5 - ty;
            let px = (yy * x - xy * y) / determinant;
            let py = (xx * y - yx * x) / determinant;
            let inside = px >= 0.0 && px < w && py >= 0.0 && py < h;
            let coverage = if inside {
                let u = px / w * columns as f64 - 0.5;
                let v = py / h * rows as f64 - 0.5;
                let (left, top) = (u.floor(), v.floor());
                let (right, down) = (u - left, v - top);
                let (left, top) = (left as i64, top as i64);
                let upper = texel(left, top) * (1.0 - right) + texel(left + 1, top) * right;
                let lower = texel(left, top + 1) * (1.0 - right) + texel(left + 1, top + 1) * right;
                upper * (1.0 - down) + lower * down
            } else {
                0.0
            };
            let alpha = (coverage * f64::from(color.a) / 255.0).round() as u8;
            out.extend_from_slice(&[color.b, color.g, color.r, alpha]);
        }
    }
    out
}

/// Triangles for an outline. More vertices than GPUI counts, or an outline that
/// it cannot fill, give nothing.
fn build(shape: &PathShape, unit: f32) -> Option<Path<Pixels>> {
    let rule = if shape.even_odd() {
        FillRule::EvenOdd
    } else {
        FillRule::NonZero
    };
    let options = FillOptions::default().with_fill_rule(rule);
    let mut builder = PathBuilder::fill().with_style(PathStyle::Fill(options));
    let at = |[x, y]: [f32; 2]| point(px(x * unit), px(y * unit));
    for contour in shape.contours() {
        builder.move_to(at(contour.start));
        for segment in &contour.segments {
            match *segment {
                Segment::Line { to } => builder.line_to(at(to)),
                Segment::Curve { control, to } => builder.curve_to(at(to), at(control)),
            }
        }
        builder.close();
    }
    let path = builder.build().ok()?;
    (!path.vertices.is_empty()).then_some(path)
}

#[cfg(test)]
#[path = "textures_tests.rs"]
mod tests;
