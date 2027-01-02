//! What painting one picture may cost, whatever the wire allows.
//!
//! The wire has such bounds too, but for one window of sixteen, and it cannot
//! know how many triangles a curve becomes. This counts what is painted, over all
//! windows of the picture, and on the surface as it is: the host may state any
//! size for a window. What does not fit is left out, and smaller operations after
//! it are still painted, up to the number of them.
//!
//! The bounds are above what real pictures need. In 3,567 recorded ones of
//! gallery entries the most were 171 times the window's area, 218 groups and 288
//! outlines in 77 groups, whose masks had 102,000 pixels along their edges.
use yebisu_scene_wire::{
    Area, Paint, Rect,
    limits::{MAX_OPERATIONS, MAX_PAINTED_WINDOWS},
};

/// Corners of painted triangles, of 32 bytes each. GPUI copies all of them for
/// every outline, and keeps two copies.
const MAX_VERTICES: usize = 512 * 1024;
/// Groups with a layer of their own. Each is at least one draw call.
const MAX_GROUPS: usize = 4096;
/// Groups with outlines. GPUI draws each on a canvas as large as the window.
const MAX_OUTLINE_GROUPS: usize = 256;
/// Textures made while painting; the next picture goes on with the rest.
const MAX_NEW_TEXTURES: usize = 4096;
/// Their pixels.
const MAX_NEW_PIXELS: usize = 4 << 20;

/// What is left for one picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Spend {
    /// Device pixels that may still be painted.
    pixels: u64,
    /// Of the screen, for one of the window in hand.
    per_pixel: f64,
    operations: usize,
    vertices: usize,
    groups: usize,
    outline_groups: usize,
    new_textures: usize,
    new_pixels: usize,
}

impl Default for Spend {
    fn default() -> Self {
        Self {
            pixels: 0,
            per_pixel: 1.0,
            operations: MAX_OPERATIONS,
            vertices: MAX_VERTICES,
            groups: MAX_GROUPS,
            outline_groups: MAX_OUTLINE_GROUPS,
            new_textures: MAX_NEW_TEXTURES,
            new_pixels: MAX_NEW_PIXELS,
        }
    }
}

/// Takes `cost` if there is as much.
macro_rules! take {
    ($left:expr, $cost:expr) => {
        $left.checked_sub($cost).map(|left| $left = left).is_some()
    };
}

impl Spend {
    /// For a picture on a surface of so many device pixels.
    pub(super) fn on(area: u64) -> Self {
        Self {
            pixels: area.saturating_mul(MAX_PAINTED_WINDOWS),
            ..Self::default()
        }
    }

    /// A window comes next whose pixels are so wide on the screen, and that has so
    /// many operations. Returns how many of them may be looked at.
    pub(super) fn begin_window(&mut self, width: f32, operations: usize) -> usize {
        self.per_pixel = f64::from(width).powi(2);
        let taken = operations.min(self.operations);
        self.operations -= taken;
        taken
    }

    /// Takes so many pixels of the window in hand.
    pub(super) fn pixels(&mut self, pixels: u64) -> bool {
        take!(self.pixels, (pixels as f64 * self.per_pixel).round() as u64)
    }

    pub(super) fn vertices(&mut self, count: usize) -> bool {
        take!(self.vertices, count)
    }

    /// Whether a group gets a layer of its own. Otherwise it shares the one
    /// before it, where GPUI sorts by kind.
    pub(super) fn group(&mut self) -> bool {
        take!(self.groups, 1)
    }

    pub(super) fn outline_group(&mut self) -> bool {
        take!(self.outline_groups, 1)
    }

    pub(super) fn has_room_for_texture(&self, pixels: usize) -> bool {
        self.new_textures > 0 && self.new_pixels >= pixels
    }

    pub(super) fn texture(&mut self, pixels: usize) {
        self.new_textures = self.new_textures.saturating_sub(1);
        self.new_pixels = self.new_pixels.saturating_sub(pixels);
    }

    #[cfg(test)]
    pub(super) const fn painted_vertices(&self) -> usize {
        MAX_VERTICES - self.vertices
    }
}

/// The pixels of an operation that can be seen, without those of an outline or a
/// turned mask, whose place is known only once it is made.
pub(super) fn seen(paint: &Paint, clip: Area) -> u64 {
    let rect = match *paint {
        Paint::Fill { rect, .. }
        | Paint::Hole { rect, .. }
        | Paint::Quad { rect, .. }
        | Paint::Image { rect, .. }
        | Paint::Mask {
            rect, matrix: None, ..
        } => rect,
        Paint::Shadow {
            inset: Some(inset), ..
        } => inset.rect,
        Paint::Shadow { shape, sigma, .. } => {
            // GPUI draws three times the blur around it.
            let reach = (sigma.px() * 3.0).ceil() as i32;
            Rect {
                x: shape.x.saturating_sub(reach),
                y: shape.y.saturating_sub(reach),
                w: shape.w.saturating_add(reach.unsigned_abs() * 2),
                h: shape.h.saturating_add(reach.unsigned_abs() * 2),
            }
        }
        Paint::Line {
            x,
            y,
            width,
            thickness,
            wavy,
            ..
        } => {
            // GPUI makes a wave three times as high.
            let high = u32::from(thickness) * if wavy { 3 } else { 1 };
            Rect {
                x,
                y,
                w: width,
                h: high,
            }
        }
        Paint::Path { .. }
        | Paint::Mask {
            matrix: Some(_), ..
        } => return 0,
    };
    overlap(rect, clip)
}

/// The pixels that two boxes share.
pub(super) fn overlap(rect: Rect, clip: Area) -> u64 {
    let clip = clip.rect();
    let side = |from: i32, to: i64, clip_from: i32, clip_to: i64| {
        let length = to.min(clip_to) - i64::from(from.max(clip_from));
        u64::try_from(length).unwrap_or(0)
    };
    side(rect.x, rect.right(), clip.x, clip.right())
        * side(rect.y, rect.bottom(), clip.y, clip.bottom())
}

#[cfg(test)]
#[path = "spend_tests.rs"]
mod tests;
