//! A renderer for GPUI's headless window that draws the scene on the CPU, and the
//! same drawing straight from the operations of the wire. Both use the same few
//! shapes, so a difference is one of place, clip, order, colour or texture: what
//! the painter decides. The shapes are not those of the GPU to the last bit.
use gpui::{
    AtlasKey, AtlasTextureId, AtlasTextureKind, AtlasTile, Background, Bounds, DevicePixels, Hsla,
    PlatformAtlas, PlatformHeadlessRenderer, PolychromeSprite, PrimitiveBatch, Quad, ScaledPixels,
    Size, TileId, point,
};
use image::RgbaImage;
use std::{
    borrow::Cow,
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};
use yebisu_scene_wire as wire;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

type Texture = (Size<DevicePixels>, Arc<Vec<u8>>);

#[derive(Default)]
struct Kept {
    tiles: HashMap<AtlasKey, AtlasTile>,
    textures: HashMap<u32, Texture>,
    next: u32,
}

/// Keeps every texture's bytes. Each is in an atlas of its own, with numbers
/// that go up and down, so GPUI's sorting by atlas shuffles what it may.
#[derive(Default)]
pub(crate) struct Atlas(Mutex<Kept>);

impl Atlas {
    pub(crate) fn len(&self) -> usize {
        lock(&self.0).textures.len()
    }

    fn texture(&self, tile: &AtlasTile) -> Option<Texture> {
        lock(&self.0).textures.get(&tile.texture_id.index).cloned()
    }
}

impl PlatformAtlas for Atlas {
    fn get_or_insert_with<'a>(
        &self,
        key: AtlasKey,
        build: &mut dyn FnMut() -> gpui::Result<Option<(Size<DevicePixels>, Cow<'a, [u8]>)>>,
    ) -> gpui::Result<Option<AtlasTile>> {
        let mut kept = lock(&self.0);
        if let Some(tile) = kept.tiles.get(&key) {
            return Ok(Some(*tile));
        }
        let Some((size, bytes)) = build()? else {
            return Ok(None);
        };
        kept.next += 1;
        let index = kept.next.reverse_bits();
        let tile = AtlasTile {
            texture_id: AtlasTextureId {
                index,
                kind: AtlasTextureKind::Polychrome,
            },
            tile_id: TileId(kept.next),
            padding: 0,
            bounds: Bounds {
                origin: point(DevicePixels(0), DevicePixels(0)),
                size,
            },
        };
        kept.textures
            .insert(index, (size, Arc::new(bytes.into_owned())));
        kept.tiles.insert(key, tile);
        Ok(Some(tile))
    }

    fn remove(&self, key: &AtlasKey) {
        let mut kept = lock(&self.0);
        if let Some(tile) = kept.tiles.remove(key) {
            kept.textures.remove(&tile.texture_id.index);
        }
    }

    fn contains(&self, key: &AtlasKey) -> bool {
        lock(&self.0).tiles.contains_key(key)
    }
}

pub(crate) struct Easel {
    pub(crate) atlas: Arc<Atlas>,
    /// Device pixels. GPUI's test window has a scale of its own.
    pub(crate) size: (u32, u32),
}

impl PlatformHeadlessRenderer for Easel {
    fn render_scene_to_image(
        &mut self,
        scene: &gpui::Scene,
        _: Size<DevicePixels>,
    ) -> gpui::Result<RgbaImage> {
        let mut sheet = Sheet::new(self.size.0, self.size.1);
        for batch in scene.batches() {
            match batch {
                PrimitiveBatch::Quads(range) => {
                    for quad in scene.quads.get(range).into_iter().flatten() {
                        sheet.gpui_quad(quad);
                    }
                }
                PrimitiveBatch::PolychromeSprites { range, .. } => {
                    for sprite in scene.polychrome_sprites.get(range).into_iter().flatten() {
                        sheet.gpui_sprite(sprite, &self.atlas);
                    }
                }
                PrimitiveBatch::Underlines(range) => {
                    for line in scene.underlines.get(range).into_iter().flatten() {
                        let clip = edges(line.content_mask.bounds);
                        sheet.fill(edges(line.bounds), clip, unit(line.color));
                    }
                }
                PrimitiveBatch::Shadows(range) => {
                    for shadow in scene.shadows.get(range).into_iter().flatten() {
                        let inset = shadow.inset != 0;
                        sheet.shadow(
                            edges(shadow.bounds),
                            inset.then(|| edges(shadow.element_bounds)),
                            shadow.blur_radius.as_f32(),
                            edges(shadow.content_mask.bounds),
                            unit(shadow.color),
                        );
                    }
                }
                PrimitiveBatch::Paths(range) => {
                    for path in scene.paths.get(range).into_iter().flatten() {
                        let clip = edges(path.content_mask.bounds);
                        let corner = |at: gpui::Point<ScaledPixels>| [at.x.as_f32(), at.y.as_f32()];
                        let corners: Vec<[f32; 2]> = path
                            .vertices
                            .iter()
                            .map(|vertex| corner(vertex.xy_position))
                            .collect();
                        let ink = solid(&path.color);
                        sheet.each(edges(path.bounds), clip, |x, y| {
                            let inside = corners
                                .as_chunks::<3>()
                                .0
                                .iter()
                                .any(|it| in_triangle(it, x, y));
                            (ink, if inside { 1.0 } else { 0.0 })
                        });
                    }
                }
                _ => gpui::Result::Err(std::io::Error::other("a primitive nobody paints"))?,
            }
        }
        Ok(sheet.image())
    }

    fn render_scene(&mut self, _: &gpui::Scene, _: Size<DevicePixels>) -> gpui::Result<()> {
        Ok(())
    }

    fn sprite_atlas(&self) -> Arc<dyn PlatformAtlas> {
        self.atlas.clone()
    }
}

/// Left, top, right, bottom.
type Edges = [f32; 4];

fn edges(bounds: Bounds<ScaledPixels>) -> Edges {
    [bounds.left(), bounds.top(), bounds.right(), bounds.bottom()].map(ScaledPixels::as_f32)
}

fn unit(color: Hsla) -> [f32; 4] {
    let color = gpui::Rgba::from(color);
    [color.r, color.g, color.b, color.a]
}

fn solid(background: &Background) -> [f32; 4] {
    background.as_solid().map_or([1.0, 0.0, 1.0, 1.0], unit)
}

fn in_triangle([a, b, c]: &[[f32; 2]; 3], x: f32, y: f32) -> bool {
    let side = |p: &[f32; 2], q: &[f32; 2]| (q[0] - p[0]) * (y - p[1]) - (q[1] - p[1]) * (x - p[0]);
    let sides = [side(a, b), side(b, c), side(c, a)];
    sides.iter().all(|side| *side >= 0.0) || sides.iter().all(|side| *side <= 0.0)
}

/// How much of a pixel at `x`, `y` a rounded rectangle covers.
fn rounded(x: f32, y: f32, [left, top, right, bottom]: Edges, radii: [f32; 4]) -> f32 {
    let (cx, cy) = ((left + right) / 2.0, (top + bottom) / 2.0);
    let radius = match (x < cx, y < cy) {
        (true, true) => radii[0],
        (false, true) => radii[1],
        (false, false) => radii[2],
        (true, false) => radii[3],
    };
    let dx = (x - cx).abs() - (right - left) / 2.0 + radius;
    let dy = (y - cy).abs() - (bottom - top) / 2.0 + radius;
    let outside = dx.max(0.0).hypot(dy.max(0.0));
    (0.5 - (outside + dx.max(dy).min(0.0) - radius)).clamp(0.0, 1.0)
}

/// An opaque black picture that things are drawn on.
pub(crate) struct Sheet {
    width: u32,
    height: u32,
    pixels: Vec<[f32; 3]>,
}

impl Sheet {
    pub(crate) fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            pixels: vec![[0.0; 3]; (width * height) as usize],
        }
    }

    pub(crate) fn image(self) -> RgbaImage {
        RgbaImage::from_fn(self.width, self.height, |x, y| {
            let at = (y * self.width + x) as usize;
            let pixel = self.pixels.get(at).copied().unwrap_or_default();
            let [r, g, b] = pixel.map(|channel| (channel * 255.0).round() as u8);
            image::Rgba([r, g, b, 255])
        })
    }

    /// Blends a colour onto every pixel whose centre is inside both.
    fn each(&mut self, area: Edges, clip: Edges, ink: impl Fn(f32, f32) -> ([f32; 4], f32)) {
        let first = |edge: f32, clip: f32| (edge.max(clip).max(0.0) - 0.5).ceil() as u32;
        let last = |edge: f32, clip: f32, end: u32| {
            ((edge.min(clip) - 0.5).ceil().max(0.0) as u32).min(end)
        };
        for y in first(area[1], clip[1])..last(area[3], clip[3], self.height) {
            for x in first(area[0], clip[0])..last(area[2], clip[2], self.width) {
                let ([r, g, b, a], coverage) = ink(x as f32 + 0.5, y as f32 + 0.5);
                let alpha = a * coverage;
                if let Some(pixel) = self.pixels.get_mut((y * self.width + x) as usize) {
                    for (own, new) in pixel.iter_mut().zip([r, g, b]) {
                        *own += (new - *own) * alpha;
                    }
                }
            }
        }
    }

    fn fill(&mut self, area: Edges, clip: Edges, ink: [f32; 4]) {
        self.each(area, clip, |_, _| (ink, 1.0));
    }

    fn quad(
        &mut self,
        (area, clip): (Edges, Edges),
        (radii, widths): ([f32; 4], [f32; 4]),
        (back, border): ([f32; 4], [f32; 4]),
    ) {
        let [top, right, bottom, left] = widths;
        let inner = [
            area[0] + left,
            area[1] + top,
            area[2] - right,
            area[3] - bottom,
        ];
        let most = [
            left.max(top),
            top.max(right),
            right.max(bottom),
            bottom.max(left),
        ];
        let mut inner_radii = radii;
        for (radius, width) in inner_radii.iter_mut().zip(most) {
            *radius = (*radius - width).max(0.0);
        }
        self.each(area, clip, |x, y| {
            let outer = rounded(x, y, area, radii);
            let edge = (1.0 - rounded(x, y, inner, inner_radii)) * border[3];
            let alpha = edge + back[3] * (1.0 - edge);
            if alpha <= 0.0 {
                return ([0.0; 4], 0.0);
            }
            let mut ink = [0.0, 0.0, 0.0, alpha];
            for (at, channel) in ink.iter_mut().take(3).enumerate() {
                let over = border[at] * edge + back[at] * back[3] * (1.0 - edge);
                *channel = over / alpha;
            }
            (ink, outer)
        });
    }

    fn gpui_quad(&mut self, quad: &Quad) {
        let radii = &quad.corner_radii;
        let radii = [
            radii.top_left,
            radii.top_right,
            radii.bottom_right,
            radii.bottom_left,
        ];
        let widths = &quad.border_widths;
        let widths = [widths.top, widths.right, widths.bottom, widths.left];
        self.quad(
            (edges(quad.bounds), edges(quad.content_mask.bounds)),
            (
                radii.map(ScaledPixels::as_f32),
                widths.map(ScaledPixels::as_f32),
            ),
            (solid(&quad.background), unit(quad.border_color)),
        );
    }

    fn shadow(
        &mut self,
        shape: Edges,
        element: Option<Edges>,
        sigma: f32,
        clip: Edges,
        ink: [f32; 4],
    ) {
        // Flat instead of blurred: only the boxes are compared.
        let reach = sigma * 3.0;
        let [left, top, right, bottom] = shape;
        let area = element.unwrap_or([left - reach, top - reach, right + reach, bottom + reach]);
        self.each(area, clip, |x, y| {
            let hit = x >= left && x < right && y >= top && y < bottom;
            let coverage = match (element.is_some(), hit) {
                (false, true) | (true, false) => 0.5,
                (false, false) => 0.125,
                (true, true) => 0.0,
            };
            (ink, coverage)
        });
    }

    /// BGRA bytes stretched over `area`.
    fn picture(
        &mut self,
        (area, clip): (Edges, Edges),
        radii: [f32; 4],
        (width, height, bytes): (f32, f32, &[u8]),
        [left, top, wide, high]: [f32; 4],
    ) {
        let texel = |column: f32, row: f32| -> [f32; 4] {
            let column = column.clamp(left, left + wide - 1.0) as usize;
            let row = row.clamp(top, top + high - 1.0) as usize;
            let at = (row * width as usize + column) * 4;
            let pixel = bytes.get(at..at + 4).unwrap_or(&[0; 4]);
            [2, 1, 0, 3].map(|channel: usize| f32::from(pixel[channel]) / 255.0)
        };
        debug_assert!(left + wide <= width && top + high <= height);
        let radii = {
            let most = (area[2] - area[0]).min(area[3] - area[1]) / 2.0;
            radii.map(|radius| radius.min(most))
        };
        self.each(area, clip, |x, y| {
            let u = left + (x - area[0]) / (area[2] - area[0]) * wide - 0.5;
            let v = top + (y - area[1]) / (area[3] - area[1]) * high - 0.5;
            let (right, down) = (u - u.floor(), v - v.floor());
            let mix = |a: [f32; 4], b: [f32; 4], t: f32| {
                std::array::from_fn::<f32, 4, _>(|at| a[at] + (b[at] - a[at]) * t)
            };
            let upper = mix(
                texel(u.floor(), v.floor()),
                texel(u.floor() + 1.0, v.floor()),
                right,
            );
            let lower = mix(
                texel(u.floor(), v.floor() + 1.0),
                texel(u.floor() + 1.0, v.floor() + 1.0),
                right,
            );
            (mix(upper, lower, down), rounded(x, y, area, radii))
        });
    }

    fn gpui_sprite(&mut self, sprite: &PolychromeSprite, atlas: &Atlas) {
        let Some((size, bytes)) = atlas.texture(&sprite.tile) else {
            return;
        };
        let radii = &sprite.corner_radii;
        let radii = [
            radii.top_left,
            radii.top_right,
            radii.bottom_right,
            radii.bottom_left,
        ];
        let part = sprite.tile.bounds;
        let part = [
            part.origin.x,
            part.origin.y,
            part.size.width,
            part.size.height,
        ];
        self.picture(
            (edges(sprite.bounds), edges(sprite.content_mask.bounds)),
            radii.map(ScaledPixels::as_f32),
            (size.width.0 as f32, size.height.0 as f32, &bytes),
            part.map(|side| side.0 as f32),
        );
    }

    /// As GPUI's sprite shader does it: from the pixel back to the mask.
    fn turned(
        &mut self,
        tile: &wire::Tile,
        own: Edges,
        clip: Edges,
        ink: [f32; 4],
        matrix: &wire::Matrix,
    ) {
        let [xx, xy, yx, yy] = matrix.linear;
        let [tx, ty] = matrix.window_translation([own[0] as i32, own[1] as i32]);
        let determinant = xx * yy - xy * yx;
        let (columns, rows) = (i32::from(tile.width()), i32::from(tile.height()));
        let texel = |column: f32, row: f32| {
            let column = (column as i32).clamp(0, columns - 1);
            let row = (row as i32).clamp(0, rows - 1);
            let at = (row * columns + column) as usize;
            f32::from(tile.bytes().get(at).copied().unwrap_or_default()) / 255.0
        };
        self.each(clip, clip, |x, y| {
            let (x, y) = (x - tx, y - ty);
            let (x, y) = (
                (yy * x - xy * y) / determinant,
                (xx * y - yx * x) / determinant,
            );
            if x < own[0] || x >= own[2] || y < own[1] || y >= own[3] {
                return (ink, 0.0);
            }
            let u = (x - own[0]) / (own[2] - own[0]) * columns as f32 - 0.5;
            let v = (y - own[1]) / (own[3] - own[1]) * rows as f32 - 0.5;
            let (left, top) = (u.floor(), v.floor());
            let (right, down) = (u - left, v - top);
            let row = |row: f32| texel(left, row) * (1.0 - right) + texel(left + 1.0, row) * right;
            (ink, row(top) * (1.0 - down) + row(top + 1.0) * down)
        });
    }

    /// One operation of the wire, painted as docs/remote-scene.md says.
    pub(crate) fn operation(&mut self, scene: &wire::Scene, op: &wire::Op) {
        let clip = area(op.clip.rect());
        let ink =
            |color: wire::Rgba| [color.r, color.g, color.b, color.a].map(|c| f32::from(c) / 255.0);
        let back = |background: wire::Background| match background {
            wire::Background::Solid(color) => ink(color),
            _ => [1.0, 0.0, 1.0, 1.0],
        };
        let lengths = |fixed: [wire::Fix; 4]| fixed.map(wire::Fix::px);
        match op.paint {
            wire::Paint::Fill { rect, color } | wire::Paint::Hole { rect, color, .. } => {
                self.fill(area(rect), clip, ink(color));
            }
            wire::Paint::Quad {
                rect,
                background,
                border,
                radii,
                widths,
                ..
            } => self.quad(
                (area(rect), clip),
                (lengths(radii), lengths(widths)),
                (back(background), ink(border)),
            ),
            wire::Paint::Shadow {
                shape,
                sigma,
                color,
                inset,
                ..
            } => self.shadow(
                area(shape),
                inset.map(|inset| area(inset.rect)),
                sigma.px(),
                clip,
                ink(color),
            ),
            wire::Paint::Line {
                x,
                y,
                width,
                thickness,
                color,
                wavy,
            } => {
                let height = u32::from(thickness) * if wavy { 3 } else { 1 };
                let line = wire::Rect {
                    x,
                    y,
                    w: width,
                    h: height,
                };
                self.fill(area(line), clip, ink(color));
            }
            wire::Paint::Mask {
                tile,
                rect,
                color,
                matrix: None,
            } => {
                let Some(tile) = scene.tiles.get(&tile) else {
                    return;
                };
                let (width, height) = (f32::from(tile.width()), f32::from(tile.height()));
                let bytes: Vec<u8> = tile
                    .bytes()
                    .iter()
                    .flat_map(|coverage| {
                        let alpha = u16::from(*coverage) * u16::from(color.a);
                        [color.b, color.g, color.r, ((alpha + 127) / 255) as u8]
                    })
                    .collect();
                let whole = [0.0, 0.0, width, height];
                self.picture((area(rect), clip), [0.0; 4], (width, height, &bytes), whole);
            }
            wire::Paint::Image {
                tile,
                rect,
                source,
                radii,
                opacity,
                gray: false,
            } => {
                let Some(tile) = scene.tiles.get(&tile) else {
                    return;
                };
                let (width, height) = (f32::from(tile.width()), f32::from(tile.height()));
                let part = source.map_or([0.0, 0.0, width, height], |part| {
                    [part.x, part.y, part.w, part.h].map(f32::from)
                });
                let mut bytes = tile.bytes().to_vec();
                for alpha in bytes.iter_mut().skip(3).step_by(4) {
                    let faded = u16::from(*alpha) * u16::from(opacity);
                    *alpha = ((faded + 127) / 255) as u8;
                }
                let texture = (width, height, bytes.as_slice());
                self.picture((area(rect), clip), lengths(radii), texture, part);
            }
            wire::Paint::Mask {
                tile,
                rect,
                color,
                matrix: Some(matrix),
            } => {
                if let Some(tile) = scene.tiles.get(&tile) {
                    self.turned(tile, area(rect), clip, ink(color), &matrix);
                }
            }
            // Tested on their own.
            wire::Paint::Image { .. } | wire::Paint::Path { .. } => {}
        }
    }
}

fn area(rect: wire::Rect) -> Edges {
    [
        rect.x as f32,
        rect.y as f32,
        rect.right() as f32,
        rect.bottom() as f32,
    ]
}
