//! Paints one checked picture with the public calls of GPUI 0.3.12.
//!
//! A frame's operations are in the host's draw order. GPUI gives primitives an
//! order of its own and sorts them by kind within it, so each group of the
//! frame gets a layer as large as the picture: layers that overlap are drawn
//! one after the other, and within a group GPUI's sorting is the host's.
//!
//! Nothing is painted here that is still to be made on a worker (`textures.rs`),
//! and nothing above what one picture may cost (`spend.rs`).
use super::{
    gradient,
    spend::{overlap, seen},
    textures::{Store, Turn, Turned},
};
use gpui::{
    BorderStyle, Bounds, BoxShadow, ColorSpace, ContentMask, Corners, Edges, Hsla, PaintQuad,
    Pixels, Point, UnderlineStyle, Window, checkerboard, fill, linear_color_stop, linear_gradient,
    pattern_slash, point, px, size, solid_background,
};
use std::sync::Arc;
use yebisu_scene_client::Placement;
use yebisu_scene_wire::{Area, Background, Fix, Inset, Op, Paint, Rect, Rgba, Scene};

/// Masks and shadow boxes are widened to whole pixels by GPUI. This much inside
/// them, in device pixels, no rounding error can cost another one.
const INSET: f32 = 0.25;
/// `pattern_slash` packs its two lengths into 32 bits and overflows above this.
const MAX_STRIPE: f32 = 256.0;

/// A colour of the wire for GPUI.
pub(super) fn color(color: Rgba) -> Hsla {
    let unit = |channel: u8| f32::from(channel) / 255.0;
    gpui::Rgba {
        r: unit(color.r),
        g: unit(color.g),
        b: unit(color.b),
        a: unit(color.a),
    }
    .into()
}

/// Where the picture is, in points of the app's window.
pub(super) fn bounds_of(bounds: yebisu_scene_client::Bounds) -> Bounds<Pixels> {
    Bounds::new(
        point(px(bounds.x), px(bounds.y)),
        size(px(bounds.width), px(bounds.height)),
    )
}

/// Paints the picture and returns how many operations had to be left out.
pub(super) fn paint(
    scene: &Scene,
    epoch: u32,
    place: &Placement,
    store: &mut Store,
    window: &mut Window,
) -> usize {
    let whole = bounds_of(place.bounds);
    let width = place.per_pixel() * window.scale_factor();
    let room = store.spend.begin_window(width, scene.ops.len());
    let (mut rest, beyond) = scene.ops.split_at(room);
    let mut painter = Painter {
        store,
        scene,
        epoch,
        origin: whole.origin,
        unit: place.per_pixel(),
        has_outlines: None,
        omitted: beyond.len(),
    };
    // Under a layer of its own, as everything of the host's window is on black.
    window.paint_layer(whole, |window| {
        window.paint_quad(fill(whole, gpui::black()))
    });
    while !rest.is_empty() {
        let next = rest.iter().skip(1).position(|op| op.group);
        // What is above the number of layers shares the last one.
        let next = next.filter(|_| painter.store.spend.group());
        let (group, after) = rest.split_at(next.map_or(rest.len(), |at| at + 1));
        painter.has_outlines = None;
        window.paint_layer(whole, |window| {
            for op in group {
                painter.paint(op, window);
            }
        });
        rest = after;
    }
    painter.omitted
}

struct Painter<'a> {
    store: &'a mut Store,
    scene: &'a Scene,
    epoch: u32,
    origin: Point<Pixels>,
    /// Points per device pixel of the picture.
    unit: f32,
    /// Whether the group in hand may have outlines, once it has one.
    has_outlines: Option<bool>,
    omitted: usize,
}

impl Painter<'_> {
    fn at(&self, x: f32, y: f32) -> Point<Pixels> {
        self.origin + point(px(x * self.unit), px(y * self.unit))
    }

    fn length(&self, pixels: f32) -> Pixels {
        px(pixels * self.unit)
    }

    /// The rectangle, `inset` device pixels smaller on every side.
    fn bounds(&self, rect: Rect, inset: f32) -> Bounds<Pixels> {
        let (left, top) = (rect.x as f32, rect.y as f32);
        let (right, bottom) = (rect.right() as f32, rect.bottom() as f32);
        Bounds::from_corners(
            self.at(left + inset, top + inset),
            self.at(right - inset, bottom - inset),
        )
    }

    /// Top left, top right, bottom right, bottom left.
    fn corners(&self, radii: [Fix; 4]) -> Corners<Pixels> {
        let [top_left, top_right, bottom_right, bottom_left] =
            radii.map(|radius| self.length(radius.px()));
        Corners {
            top_left,
            top_right,
            bottom_right,
            bottom_left,
        }
    }

    fn paint(&mut self, op: &Op, window: &mut Window) {
        if op.clip.is_empty() {
            return;
        }
        if !self.store.spend.pixels(seen(&op.paint, op.clip)) {
            self.omitted += 1;
            return;
        }
        let mask = ContentMask {
            bounds: self.bounds(op.clip.rect(), INSET),
        };
        window.with_content_mask(Some(mask), |window| {
            if self.paint_clipped(&op.paint, op.clip, window).is_none() {
                self.omitted += 1;
            }
        });
    }

    /// `None` when it could not be painted: out of budget, or refused by GPUI.
    fn paint_clipped(&mut self, paint: &Paint, clip: Area, window: &mut Window) -> Option<()> {
        match *paint {
            Paint::Fill { rect, color: ink }
            | Paint::Hole {
                rect, color: ink, ..
            } => window.paint_quad(fill(self.bounds(rect, 0.0), color(ink))),
            Paint::Quad {
                rect,
                background,
                border,
                radii,
                widths,
                dashed,
            } => {
                let [top, right, bottom, left] = widths.map(|width| self.length(width.px()));
                window.paint_quad(PaintQuad {
                    bounds: self.bounds(rect, 0.0),
                    corner_radii: self.corners(radii),
                    background: self.background(background, None),
                    border_widths: Edges {
                        top,
                        right,
                        bottom,
                        left,
                    },
                    border_color: color(border),
                    border_style: if dashed {
                        BorderStyle::Dashed
                    } else {
                        BorderStyle::Solid
                    },
                });
            }
            Paint::Shadow {
                shape,
                radii,
                sigma,
                color: ink,
                inset,
            } => self.shadow(shape, radii, sigma, ink, inset, window),
            Paint::Path {
                path,
                x,
                y,
                background,
            } => {
                let [left, top, width, height] = self.scene.paths.get(&path)?.bounds();
                let whole = [left + x as f32, top + y as f32, width, height];
                let built = self.store.outline(self.epoch, path)?;
                // It was built at the picture's own scale, which is not the one of
                // a picture that is shown at another size for a moment.
                let stretch = self.unit * self.scene.scale;
                let by = self.at(x as f32, y as f32);
                let mut bounds = built.bounds.map(|side| side * stretch);
                bounds.origin += by;
                let visible = bounds.intersect(&window.content_mask().bounds);
                if visible.is_empty() {
                    return Some(());
                }
                let painted = self.pixels(visible);
                let [_, _, wide, high] = painted;
                if !*self
                    .has_outlines
                    .get_or_insert_with(|| self.store.spend.outline_group())
                    || !self.store.spend.pixels((wide * high).ceil() as u64)
                    || !self.store.spend.vertices(built.vertices.len())
                {
                    return None;
                }
                let mut outline = Arc::unwrap_or_clone(built);
                outline.bounds = bounds;
                for vertex in &mut outline.vertices {
                    vertex.xy_position = vertex.xy_position.map(|side| side * stretch) + by;
                }
                let background = self.background(background, Some((whole, painted)));
                window.paint_path(outline, background);
            }
            Paint::Line {
                x,
                y,
                width,
                thickness,
                color: ink,
                wavy,
            } => window.paint_underline(
                self.at(x as f32, y as f32),
                self.length(width as f32),
                &UnderlineStyle {
                    thickness: self.length(f32::from(thickness)),
                    color: Some(color(ink)),
                    wavy,
                },
            ),
            Paint::Mask {
                tile,
                rect,
                color: ink,
                matrix: None,
            } => {
                let pixels = self.scene.tiles.get(&tile)?;
                let image = self.store.mask(self.epoch, tile, pixels, ink)?;
                let bounds = self.bounds(rect, 0.0);
                let square = Corners::default();
                let painted = window.paint_image(bounds, bounds, square, image, 0, false);
                return painted.ok();
            }
            Paint::Mask {
                tile,
                rect,
                color: ink,
                matrix: Some(matrix),
            } => {
                let pixels = self.scene.tiles.get(&tile)?;
                let turn = Turn {
                    rect,
                    matrix,
                    clip,
                    color: ink,
                };
                let Turned { image, part } = self.store.turned(self.epoch, tile, pixels, turn)?;
                let part = Rect {
                    x: part.x.saturating_add(rect.x),
                    y: part.y.saturating_add(rect.y),
                    ..part
                };
                if !self.store.spend.pixels(overlap(part, clip)) {
                    return None;
                }
                let bounds = self.bounds(part, 0.0);
                let square = Corners::default();
                let painted = window.paint_image(bounds, bounds, square, image, 0, false);
                return painted.ok();
            }
            Paint::Image {
                tile,
                rect,
                source,
                radii,
                opacity,
                gray,
            } => {
                let pixels = self.scene.tiles.get(&tile)?;
                let image = self.store.picture(self.epoch, tile, pixels, opacity)?;
                let bounds = self.bounds(rect, 0.0);
                let all = [pixels.width(), pixels.height()].map(f32::from);
                let image_bounds = source.map_or(bounds, |part| spread(bounds, part, all));
                let radii = self.corners(radii);
                let painted = window.paint_image(bounds, image_bounds, radii, image, 0, gray);
                return painted.ok();
            }
        }
        Some(())
    }

    fn shadow(
        &self,
        shape: Rect,
        radii: [Fix; 4],
        sigma: Fix,
        ink: Rgba,
        inset: Option<Inset>,
        window: &mut Window,
    ) {
        let mut shadow = BoxShadow {
            color: color(ink),
            offset: Point::default(),
            // GPUI's shader takes it as the standard deviation.
            blur_radius: self.length(sigma.px()),
            spread_radius: Pixels::ZERO,
            inset: inset.is_some(),
        };
        let Some(element) = inset else {
            let (bounds, radii) = (self.bounds(shape, INSET), self.corners(radii));
            window.paint_drop_shadows(bounds, radii, &[shadow]);
            return;
        };
        // GPUI derives the hole from the element, as the host did.
        let (outer, hole) = (self.bounds(element.rect, 0.0), self.bounds(shape, 0.0));
        shadow.offset = hole.center() - outer.center();
        shadow.spread_radius = (outer.size.width - hole.size.width) / 2.0;
        let bounds = self.bounds(element.rect, INSET);
        window.paint_inset_shadows(bounds, self.corners(element.radii), &[shadow]);
    }

    /// Back to device pixels of the picture.
    fn pixels(&self, bounds: Bounds<Pixels>) -> gradient::Frame {
        let corner = bounds.origin - self.origin;
        let sides = [corner.x, corner.y, bounds.size.width, bounds.size.height];
        sides.map(|side| f32::from(side) / self.unit)
    }

    /// `clipped` is the box of an outline, and what GPUI will take for it.
    fn background(
        &self,
        background: Background,
        clipped: Option<(gradient::Frame, gradient::Frame)>,
    ) -> gpui::Background {
        match background {
            Background::Solid(ink) => solid_background(color(ink)),
            Background::Linear {
                oklab,
                angle,
                stops: [from, to],
            } => {
                let at = [from.at, to.at];
                let (angle, [start, end]) = clipped.map_or((angle, at), |(whole, part)| {
                    gradient::reframed(angle, at, whole, part)
                });
                let gradient = linear_gradient(
                    angle,
                    linear_color_stop(color(from.color), start),
                    linear_color_stop(color(to.color), end),
                );
                gradient.color_space(if oklab {
                    ColorSpace::Oklab
                } else {
                    ColorSpace::Srgb
                })
            }
            Background::Slash {
                color: ink,
                width,
                interval,
            } => pattern_slash(color(ink), width.min(MAX_STRIPE), interval.min(MAX_STRIPE)),
            Background::Checker { color: ink, cell } => checkerboard(color(ink), cell),
        }
    }
}

/// Where the whole picture would be if `part` of it fills `bounds`.
fn spread(bounds: Bounds<Pixels>, part: Area, [width, height]: [f32; 2]) -> Bounds<Pixels> {
    let [x, y, w, h] = [part.x, part.y, part.w, part.h].map(f32::from);
    let (wide, high) = (bounds.size.width / w, bounds.size.height / h);
    Bounds::new(
        point(bounds.origin.x - wide * x, bounds.origin.y - high * y),
        size(wide * width, high * height),
    )
}

#[cfg(test)]
#[path = "paint_tests.rs"]
mod tests;
