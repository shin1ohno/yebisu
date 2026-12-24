//! Scenes from a seed: the same on every machine and every run.

use std::{collections::HashMap, sync::Arc};

use yebisu_scene_wire::{
    Area, Background, Contour, Fix, Inset, Kinds, Matrix, Notes, Op, Paint, PathShape, Rect,
    Region, Rgba, Scene, Segment, Stop, TextLine, Tile, TileFormat,
};

use super::Outcome;

/// SplitMix64.
pub struct Random(pub u64);

impl Random {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut value = self.0;
        value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        value ^ (value >> 31)
    }

    /// `low..high`.
    pub fn range(&mut self, low: i32, high: i32) -> i32 {
        let span = u64::from(high.abs_diff(low).max(1));
        low + (self.next() % span) as i32
    }

    pub fn below(&mut self, count: usize) -> usize {
        (self.next() % count.max(1) as u64) as usize
    }

    pub fn chance(&mut self, of: u64) -> bool {
        self.next().is_multiple_of(of)
    }

    pub fn unit(&mut self) -> f32 {
        (self.next() % 10_000) as f32 / 10_000.0
    }

    pub fn color(&mut self) -> Rgba {
        let [r, g, b, a, ..] = self.next().to_le_bytes();
        // Few colours, as in a real window, and mostly opaque.
        Rgba::new(r & 0xc0, g & 0xc0, b & 0xc0, if a < 160 { 255 } else { a })
    }

    fn rect(&mut self, window: Area) -> Rect {
        Rect {
            x: self.range(-20, window.w.into()),
            y: self.range(-20, window.h.into()),
            w: self.range(1, 60) as u32,
            h: self.range(1, 40) as u32,
        }
    }

    fn radii(&mut self, rect: Rect) -> [Fix; 4] {
        let half = rect.w.min(rect.h) as f32 / 2.0;
        match self.below(3) {
            0 => [Fix::ZERO; 4],
            1 => [Fix::from_px(self.unit() * half); 4],
            _ => std::array::from_fn(|_| Fix::from_px(self.unit() * half)),
        }
    }

    fn background(&mut self) -> Background {
        let stop = |random: &mut Self| Stop {
            color: random.color(),
            at: random.unit(),
        };
        match self.below(8) {
            0 => Background::Linear {
                oklab: self.chance(2),
                angle: self.range(-360, 720) as f32,
                stops: [stop(self), stop(self)],
            },
            1 => Background::Slash {
                color: self.color(),
                width: self.unit() * 4.0,
                interval: 1.0 + self.unit() * 8.0,
            },
            2 => Background::Checker {
                color: self.color(),
                cell: 1.0 + self.unit() * 20.0,
            },
            _ => Background::Solid(self.color()),
        }
    }
}

pub const TILES: u32 = 12;
pub const PATHS: u32 = 4;

/// A window of `width` by `height` with tiles 1 to 12 (the last four are
/// pictures) and paths 1 to 4, and no operations.
pub fn stage(random: &mut Random, width: u16, height: u16) -> Outcome<Scene> {
    let mut scene = Scene {
        window: 1,
        width,
        height,
        scale: 2.0,
        ..Scene::default()
    };
    for id in 1..=TILES {
        let (format, w, h) = if id > TILES - 4 {
            (TileFormat::Bgra, 16, 12)
        } else {
            (TileFormat::Coverage, 5 + id as u16, 14)
        };
        let count = usize::from(w) * usize::from(h) * format.bytes_per_pixel();
        let bytes: Vec<u8> = (0..count).map(|_| random.next() as u8).collect();
        let tile = Tile::new(format, w, h, bytes)?;
        scene.tiles.insert(id, Arc::new(tile));
    }
    for id in 1..=PATHS {
        scene.paths.insert(id, Arc::new(shape(random)?));
    }
    Ok(scene)
}

pub fn shape(random: &mut Random) -> Outcome<PathShape> {
    let point = |random: &mut Random| [random.unit() * 40.0, random.unit() * 30.0];
    let contours = (0..1 + random.below(3))
        .map(|_| Contour {
            start: point(random),
            segments: (0..3 + random.below(9))
                .map(|_| {
                    if random.chance(2) {
                        Segment::Line { to: point(random) }
                    } else {
                        Segment::Curve {
                            control: point(random),
                            to: point(random),
                        }
                    }
                })
                .collect(),
        })
        .collect();
    let even_odd = random.chance(2);
    Ok(PathShape::new(even_odd, [0.0, 0.0, 40.0, 30.0], contours)?)
}

/// One operation of any kind.
pub fn operation(random: &mut Random, window: Area) -> Op {
    let clip = match random.below(3) {
        0 => window,
        _ => window.crop(random.rect(window)),
    };
    let rect = random.rect(window);
    let color = random.color();
    let paint = match random.below(12) {
        0 => Paint::Fill { rect, color },
        1 | 2 => Paint::Quad {
            rect,
            background: random.background(),
            border: random.color(),
            radii: random.radii(rect),
            widths: std::array::from_fn(|_| Fix::from_px(random.range(0, 4) as f32)),
            dashed: random.chance(4),
        },
        3 => Paint::Shadow {
            shape: rect,
            radii: random.radii(rect),
            sigma: Fix::from_px(random.unit() * 8.0),
            color,
            inset: random.chance(2).then(|| Inset {
                rect: random.rect(window),
                radii: random.radii(rect),
            }),
        },
        4 => Paint::Path {
            path: 1 + random.below(PATHS as usize) as u32,
            x: rect.x,
            y: rect.y,
            background: random.background(),
        },
        5 => Paint::Line {
            x: rect.x,
            y: rect.y,
            width: rect.w,
            thickness: random.range(1, 5) as u16,
            color,
            wavy: random.chance(2),
        },
        6 => Paint::Image {
            tile: TILES - random.below(4) as u32,
            rect,
            source: random.chance(2).then_some(Area {
                x: 2,
                y: 3,
                w: 9,
                h: 7,
            }),
            radii: random.radii(rect),
            opacity: random.next() as u8,
            gray: random.chance(4),
        },
        7 => Paint::Hole {
            rect,
            color,
            id: random.below(5) as u32,
        },
        _ => {
            let tile = 1 + random.below(TILES as usize - 4) as u32;
            let glyph = Rect {
                w: 5 + tile,
                h: 14,
                ..rect
            };
            let turn = random.unit() * 6.0;
            Paint::Mask {
                tile,
                rect: if random.chance(5) { rect } else { glyph },
                color,
                matrix: random.chance(9).then(|| Matrix {
                    linear: [turn.cos(), -turn.sin(), turn.sin(), turn.cos()],
                    translation: [random.unit(), random.unit()],
                }),
            }
        }
    };
    Op {
        clip,
        group: random.chance(4),
        paint,
    }
}

/// Changes a list as a window does: something scrolls, appears, goes, or
/// takes another colour.
pub fn edit(random: &mut Random, scene: &mut Scene) {
    let window = Area::window(scene.width, scene.height);
    let len = scene.ops.len();
    let (at, count) = (random.below(len + 1), random.below(40));
    let end = (at + count).min(len);
    match random.below(6) {
        0 | 1 => {
            let (dx, dy) = (random.range(-9, 10), random.range(-30, 31));
            for op in scene.ops.iter_mut().skip(at).take(count) {
                move_by(&mut op.paint, dx, dy);
            }
        }
        2 => drop(scene.ops.drain(at..end.min(at + 10))),
        3 => {
            let new: Vec<_> = (0..random.below(20))
                .map(|_| operation(random, window))
                .collect();
            scene.ops.splice(at..at, new);
        }
        4 => {
            for op in scene.ops.iter_mut().skip(at).take(count.min(6)) {
                *op = operation(random, window);
            }
        }
        _ => {
            let moved: Vec<_> = scene.ops.drain(at..end).collect();
            let to = random.below(scene.ops.len() + 1);
            scene.ops.splice(to..to, moved);
        }
    }
}

pub fn move_by(paint: &mut Paint, dx: i32, dy: i32) {
    match paint {
        Paint::Fill { rect, .. }
        | Paint::Quad { rect, .. }
        | Paint::Mask { rect, .. }
        | Paint::Image { rect, .. }
        | Paint::Hole { rect, .. } => {
            rect.x += dx;
            rect.y += dy;
        }
        Paint::Shadow { shape, inset, .. } => {
            shape.x += dx;
            shape.y += dy;
            if let Some(inset) = inset {
                inset.rect.x += dx;
                inset.rect.y += dy;
            }
        }
        Paint::Path { x, y, .. } | Paint::Line { x, y, .. } => {
            *x += dx;
            *y += dy;
        }
    }
}

pub fn scene(random: &mut Random, width: u16, height: u16, count: usize) -> Outcome<Scene> {
    let mut scene = stage(random, width, height)?;
    let window = Area::window(width, height);
    scene.ops = (0..count).map(|_| operation(random, window)).collect();
    Ok(scene)
}

pub fn notes(random: &mut Random, window: Area) -> Notes {
    let area = |random: &mut Random| {
        // Never empty: such notes are not sent.
        let area = window.crop(random.rect(window));
        if area.is_empty() { window } else { area }
    };
    Notes {
        regions: (0..random.below(20))
            .map(|_| Region {
                area: area(random),
                kinds: Kinds(random.next() as u16),
            })
            .collect(),
        lines: (0..random.below(20))
            .map(|at| TextLine {
                area: area(random),
                text: "行 é line".repeat(at),
            })
            .collect(),
        caret: random.chance(2).then(|| area(random)),
        accepts_text: random.chance(2),
    }
}

/// No tiles, no paths, no operations.
pub fn empty(width: u16, height: u16) -> Scene {
    Scene {
        window: 1,
        width,
        height,
        scale: 1.0,
        ops: Vec::new(),
        tiles: HashMap::new(),
        paths: HashMap::new(),
    }
}
