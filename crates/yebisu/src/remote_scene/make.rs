//! Makes textures and outlines from what the host sent. Nothing here needs the
//! UI thread, and what can take long runs on a worker (`kitchen.rs`).
use gpui::{FillOptions, FillRule, Path, PathBuilder, PathStyle, Pixels, RenderImage, point, px};
use image::{Frame, RgbaImage};
use std::sync::Arc;
use yebisu_scene_wire::{Matrix, PathShape, Rect, Rgba, Segment, Tile};

/// BGRA with straight alpha, as `RenderImage` wants it.
pub(super) fn texture([width, height]: [u32; 2], bytes: Vec<u8>) -> Arc<RenderImage> {
    let pixels = RgbaImage::from_raw(width, height, bytes)
        .unwrap_or_else(|| RgbaImage::new(width.max(1), height.max(1)));
    Arc::new(RenderImage::new(vec![Frame::new(pixels)]))
}

/// `a * b / 255`, to the nearest.
pub(super) fn scaled(a: u8, b: u8) -> u8 {
    let product = u32::from(a) * u32::from(b) + 127;
    (product / 255) as u8
}

/// A picture, its opacity multiplied into the pixels: GPUI keeps that of
/// `paint_image` for itself.
pub(super) fn faded(picture: &[u8], opacity: u8) -> Vec<u8> {
    let mut bytes = picture.to_vec();
    if opacity < u8::MAX {
        for [.., alpha] in bytes.as_chunks_mut::<4>().0 {
            *alpha = scaled(*alpha, opacity);
        }
    }
    bytes
}

/// A mask in one colour.
pub(super) fn tinted(mask: &[u8], color: Rgba) -> Vec<u8> {
    let mut out = Vec::with_capacity(mask.len() * 4);
    for coverage in mask {
        out.extend_from_slice(&[color.b, color.g, color.r, scaled(*coverage, color.a)]);
    }
    out
}

pub(super) fn pixels(rect: Rect) -> usize {
    (rect.w as usize).saturating_mul(rect.h as usize)
}

pub(super) fn crop(a: Rect, b: Rect) -> Rect {
    let edge = |value: i64| value.clamp(i32::MIN.into(), i32::MAX.into()) as i32;
    Rect::from_edges(
        a.x.max(b.x),
        a.y.max(b.y),
        edge(a.right().min(b.right())),
        edge(a.bottom().min(b.bottom())),
    )
}

/// The whole pixels around a turned rectangle, relative to its own corner.
pub(super) fn pose_box(rect: Rect, matrix: &Matrix) -> Rect {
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
pub(super) fn sample(tile: &Tile, color: Rgba, rect: Rect, matrix: &Matrix, part: Rect) -> Vec<u8> {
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
/// it cannot fill, give nothing. One that crosses itself often takes a second for
/// the 4,096 segments that the wire allows.
pub(super) fn build(shape: &PathShape, unit: f32) -> Option<Path<Pixels>> {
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
#[path = "make_tests.rs"]
mod tests;
