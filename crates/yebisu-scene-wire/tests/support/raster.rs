//! A small painter for tests: quads as Herdr's Metal shader computes them
//! (solid backgrounds and borders), masks and pictures by nearest pixel, and
//! every other operation as its paint area in its colour. It proves that two
//! lists look the same, not how GPUI looks.

use yebisu_scene_wire::{Background, Fix, Op, Paint, Rect, Rgba, Scene};

pub struct Picture {
    width: usize,
    pixels: Vec<[f32; 3]>,
}

impl Picture {
    pub fn of(scene: &Scene) -> Self {
        let (width, height) = (usize::from(scene.width), usize::from(scene.height));
        let mut picture = Self {
            width,
            pixels: vec![[0.0; 3]; width * height],
        };
        for op in &scene.ops {
            picture.paint(scene, op);
        }
        picture
    }

    /// The largest difference of any channel, of 255.
    pub fn difference(&self, other: &Self) -> f32 {
        let pairs = self.pixels.iter().zip(&other.pixels);
        pairs
            .flat_map(|(a, b)| a.iter().zip(b))
            .map(|(a, b)| (a - b).abs() * 255.0)
            .fold(0.0, f32::max)
    }

    fn paint(&mut self, scene: &Scene, op: &Op) {
        let clip = op.clip;
        for y in clip.y..clip.y + clip.h {
            for x in clip.x..clip.x + clip.w {
                let [r, g, b, a] =
                    color_at(scene, &op.paint, f32::from(x) + 0.5, f32::from(y) + 0.5);
                if let Some(pixel) = self
                    .pixels
                    .get_mut(usize::from(y) * self.width + usize::from(x))
                {
                    for (below, above) in pixel.iter_mut().zip([r, g, b]) {
                        *below = above * a + *below * (1.0 - a);
                    }
                }
            }
        }
    }
}

const CLEAR: [f32; 4] = [0.0; 4];

fn unit(color: Rgba) -> [f32; 4] {
    [color.r, color.g, color.b, color.a].map(|channel| f32::from(channel) / 255.0)
}

fn inside(rect: Rect, x: f32, y: f32) -> bool {
    x > rect.x as f32 && y > rect.y as f32 && x < rect.right() as f32 && y < rect.bottom() as f32
}

fn faded([r, g, b, a]: [f32; 4], coverage: f32) -> [f32; 4] {
    [r, g, b, a * coverage]
}

fn color_at(scene: &Scene, paint: &Paint, x: f32, y: f32) -> [f32; 4] {
    let area = |rect: Rect, color: Rgba| {
        if inside(rect, x, y) {
            unit(color)
        } else {
            CLEAR
        }
    };
    // Which texel of a `w` by `h` tile stretched over `rect` is here.
    let texel = |rect: Rect, w: u16, h: u16| {
        let column = (x - rect.x as f32) / rect.w as f32 * f32::from(w);
        let row = (y - rect.y as f32) / rect.h as f32 * f32::from(h);
        row as usize * usize::from(w) + column as usize
    };
    match *paint {
        Paint::Fill { rect, color } | Paint::Hole { rect, color, .. } => area(rect, color),
        Paint::Quad { rect, .. } if !inside(rect, x, y) => CLEAR,
        Paint::Quad {
            rect,
            background,
            border,
            radii,
            widths,
            ..
        } => quad(rect, flat(&background), unit(border), radii, widths, x, y),
        Paint::Shadow {
            shape,
            sigma,
            color,
            inset,
            ..
        } => {
            let reach = (sigma.px() * 3.0).ceil() as i32;
            let around = Rect {
                x: shape.x - reach,
                y: shape.y - reach,
                w: shape.w + 2 * reach as u32,
                h: shape.h + 2 * reach as u32,
            };
            area(inset.map_or(around, |inset| inset.rect), color)
        }
        Paint::Path {
            path,
            x: left,
            y: top,
            background,
        } => {
            let bounds = scene.paths.get(&path).map(|path| path.bounds());
            let [bx, by, w, h] = bounds.unwrap_or_default();
            let (x, y) = (x - left as f32 - bx, y - top as f32 - by);
            if x > 0.0 && y > 0.0 && x < w && y < h {
                flat(&background)
            } else {
                CLEAR
            }
        }
        Paint::Line {
            x: left,
            y: top,
            width,
            thickness,
            color,
            wavy,
        } => {
            let h = u32::from(thickness) * if wavy { 3 } else { 1 };
            let line = Rect {
                x: left,
                y: top,
                w: width,
                h,
            };
            area(line, color)
        }
        Paint::Mask {
            tile,
            rect,
            color,
            matrix: None,
        } if inside(rect, x, y) => {
            let tile = scene.tiles.get(&tile);
            let coverage =
                tile.and_then(|tile| tile.bytes().get(texel(rect, tile.width(), tile.height())));
            faded(unit(color), f32::from(*coverage.unwrap_or(&0)) / 255.0)
        }
        Paint::Image {
            tile,
            rect,
            opacity,
            ..
        } if inside(rect, x, y) => {
            let tile = scene.tiles.get(&tile);
            let pixel = tile.and_then(|tile| {
                let at = texel(rect, tile.width(), tile.height()) * 4;
                tile.bytes().get(at..at + 4)
            });
            match pixel {
                Some([b, g, r, a]) => {
                    faded(unit(Rgba::new(*r, *g, *b, *a)), f32::from(opacity) / 255.0)
                }
                _ => CLEAR,
            }
        }
        Paint::Mask { .. } | Paint::Image { .. } => CLEAR,
    }
}

/// Backgrounds other than a colour do not matter here: their first colour.
fn flat(background: &Background) -> [f32; 4] {
    unit(match *background {
        Background::Solid(color)
        | Background::Slash { color, .. }
        | Background::Checker { color, .. } => color,
        Background::Linear {
            stops: [stop, _], ..
        } => stop.color,
    })
}

/// `quad_fragment` of Herdr's shaders.metal.
fn quad(
    rect: Rect,
    background: [f32; 4],
    border: [f32; 4],
    radii: [Fix; 4],
    widths: [Fix; 4],
    x: f32,
    y: f32,
) -> [f32; 4] {
    let ([tl, tr, br, bl], [top, right, bottom, left]) = (radii.map(Fix::px), widths.map(Fix::px));
    let (w, h) = (rect.w as f32, rect.h as f32);
    let (cx, cy) = (x - rect.x as f32 - w / 2.0, y - rect.y as f32 - h / 2.0);
    let radius = match (cx < 0.0, cy < 0.0) {
        (true, true) => tl,
        (false, true) => tr,
        (false, false) => br,
        (true, false) => bl,
    };
    let width_x = if cx < 0.0 { left } else { right };
    let width_y = if cy < 0.0 { top } else { bottom };
    let unbordered = |width: f32| if width == 0.0 { -0.5 } else { width };
    let (rx, ry) = (unbordered(width_x), unbordered(width_y));
    let (ex, ey) = (cx.abs() - w / 2.0, cy.abs() - h / 2.0);
    let (kx, ky) = (ex + radius, ey + radius);
    let (ix, iy) = (ex + rx, ey + ry);
    if ix < -0.5 && iy < -0.5 && (kx < 0.0 || ky < 0.0) {
        return background;
    }
    let outer = if radius == 0.0 {
        kx.max(ky)
    } else {
        kx.max(0.0).hypot(ky.max(0.0)) + kx.max(ky).min(0.0) - radius
    };
    let inner = if kx <= 0.0 || ky <= 0.0 {
        -ix.max(iy)
    } else if ix > 0.0 || iy > 0.0 {
        -1.0
    } else if rx == ry {
        -(outer + rx)
    } else {
        let (a, b) = ((radius - rx).max(0.0), (radius - ry).max(0.0));
        ((kx / a).hypot(ky / b) - 1.0) * (a + b) * -0.5
    };
    let coverage = |distance: f32| (0.5 - distance).clamp(0.0, 1.0);
    let mut color = background;
    // The shader lets the colour of a border without width shine through at
    // the corners; GPUI leaves that colour clear.
    if inner.max(outer) < 0.5 && widths != [Fix::ZERO; 4] {
        color = over(background, faded(border, coverage(inner)));
    }
    faded(color, coverage(outer))
}

fn over([r, g, b, a]: [f32; 4], [ar, ag, ab, aa]: [f32; 4]) -> [f32; 4] {
    let alpha = aa + a * (1.0 - aa);
    let by = if alpha == 0.0 { 1.0 } else { alpha };
    let mix = |above: f32, below: f32| (above * aa + below * a * (1.0 - aa)) / by;
    [mix(ar, r), mix(ag, g), mix(ab, b), alpha]
}
