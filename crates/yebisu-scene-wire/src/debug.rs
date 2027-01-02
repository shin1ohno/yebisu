//! A frame as JSON for tools: the form the browser painter and the test
//! client of the prototype read. Never sent, never read back.
//!
//! `{"f", "win", "w", "h", "s", "tiles", "paths", "ops", "notes"}`: `w`, `h` and
//! the rectangles of notes are logical points, operations are device pixels,
//! colours are `#rrggbbaa`. One operation is `[letter, x, y, w, h, clip, ...]`:
//! `q` quad, `s` shadow, `v` path, `u` line, `m` mask, `c` picture, `h` hole.

use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

use crate::{
    Background, Fix, Frame, Op, Paint, PathShape, Rect, Rgba, Scene, Segment, Tile, TileFormat,
    geometry::Area,
};

impl Frame {
    /// `with_content` says which tiles and paths to include, by id: a tool
    /// that keeps them asks for each only once.
    pub fn to_json(&self, mut with_content: impl FnMut(u32) -> bool) -> Value {
        let scene = &*self.scene;
        let mut tiles: Vec<_> = scene.tiles.iter().collect();
        tiles.sort_unstable_by_key(|(id, _)| **id);
        let mut paths: Vec<_> = scene.paths.iter().collect();
        paths.sort_unstable_by_key(|(id, _)| **id);
        let point = |value: u16| f32::from(value) / scene.scale;
        let area = |area: Area| json!([area.x, area.y, area.w, area.h].map(point));
        let regions = self.notes.regions.iter();
        let lines = self.notes.lines.iter();
        json!({
            "f": self.id,
            "win": scene.window,
            "w": point(scene.width),
            "h": point(scene.height),
            "s": scene.scale,
            "tiles": tiles
                .into_iter()
                .filter(|(id, _)| with_content(**id))
                .map(|(id, tile)| tile_json(*id, tile))
                .collect::<Vec<_>>(),
            "paths": paths
                .into_iter()
                .map(|(id, path)| path_json(*id, path))
                .collect::<Vec<_>>(),
            "ops": scene.ops.iter().map(|op| op_json(op, scene)).collect::<Vec<_>>(),
            "notes": {
                "r": regions
                    .map(|region| json!([area(region.area), region.kinds.0]))
                    .collect::<Vec<_>>(),
                "t": lines
                    .map(|line| json!([area(line.area), line.text]))
                    .collect::<Vec<_>>(),
                "caret": self.notes.caret.map(area),
                "accepts_text": self.notes.accepts_text,
            },
        })
    }
}

fn tile_json(id: u32, tile: &Tile) -> Value {
    let kind = match tile.format() {
        TileFormat::Coverage => "m",
        TileFormat::Bgra => "c",
    };
    let bytes = STANDARD.encode(tile.bytes());
    json!([id, kind, tile.width(), tile.height(), bytes])
}

/// `[id, even-odd, [[start, [segment, ...]], ...]]`; a segment is its end
/// point, or its control point and end point.
fn path_json(id: u32, path: &PathShape) -> Value {
    let contours: Vec<_> = path
        .contours()
        .iter()
        .map(|contour| {
            let segments: Vec<_> = contour
                .segments
                .iter()
                .map(|segment| match *segment {
                    Segment::Line { to } => json!(to),
                    Segment::Curve {
                        control: [cx, cy],
                        to: [x, y],
                    } => json!([cx, cy, x, y]),
                })
                .collect();
            json!([contour.start, segments])
        })
        .collect();
    json!([id, u8::from(path.even_odd()), contours])
}

fn op_json(op: &Op, scene: &Scene) -> Value {
    let clip = [op.clip.x, op.clip.y, op.clip.w, op.clip.h];
    let fixes = |values: [Fix; 4]| values.map(Fix::px);
    let rect = |rect: Rect| {
        [
            i64::from(rect.x),
            rect.y.into(),
            rect.w.into(),
            rect.h.into(),
        ]
    };
    let clear = [0; 4];
    match op.paint {
        Paint::Fill {
            rect: Rect { x, y, w, h },
            color,
        } => json!([
            "q",
            x,
            y,
            w,
            h,
            clip,
            hex(color),
            "#00000000",
            clear,
            clear,
            0
        ]),
        Paint::Quad {
            rect: Rect { x, y, w, h },
            background,
            border,
            radii,
            widths,
            dashed,
        } => {
            let background = background_json(&background);
            let (border, dashed) = (hex(border), u8::from(dashed));
            let (radii, widths) = (fixes(radii), fixes(widths));
            json!([
                "q", x, y, w, h, clip, background, border, radii, widths, dashed
            ])
        }
        Paint::Shadow {
            shape,
            radii,
            sigma,
            color,
            inset,
        } => {
            // The painted box comes first: the element, or the blur's reach.
            let Rect { x, y, w, h } = op.paint.extent(scene).unwrap_or(shape);
            let own_radii = fixes(inset.map_or([Fix::ZERO; 4], |inset| inset.radii));
            let (sigma, color, inset) = (sigma.px(), hex(color), u8::from(inset.is_some()));
            let (shape, radii) = (rect(shape), fixes(radii));
            json!([
                "s", x, y, w, h, clip, sigma, own_radii, color, inset, shape, radii
            ])
        }
        Paint::Path {
            path,
            x,
            y,
            background,
        } => {
            let bounds = scene.paths.get(&path).map(|path| path.bounds());
            let [left, top, w, h] = bounds.unwrap_or_default();
            let (left, top) = (left + x as f32, top + y as f32);
            let background = background_json(&background);
            json!(["v", x, y, w, h, clip, path, background, [left, top, w, h]])
        }
        Paint::Line {
            x,
            y,
            width,
            thickness,
            color,
            wavy,
        } => {
            let height = u32::from(thickness) * if wavy { 3 } else { 1 };
            let wavy = u8::from(wavy);
            json!(["u", x, y, width, height, clip, hex(color), thickness, wavy])
        }
        Paint::Mask {
            tile,
            rect: Rect { x, y, w, h },
            color,
            matrix,
        } => {
            let matrix = matrix.map_or(json!(0), |matrix| {
                let ([a, b, c, d], [tx, ty]) = (matrix.linear, matrix.window_translation([x, y]));
                json!([a, b, c, d, tx, ty])
            });
            json!(["m", x, y, w, h, clip, tile, hex(color), matrix])
        }
        Paint::Image {
            tile,
            rect: Rect { x, y, w, h },
            source,
            radii,
            opacity,
            gray,
        } => {
            let (gray, opacity) = (u8::from(gray), f32::from(opacity) / 255.0);
            let source = source.map(|source| [source.x, source.y, source.w, source.h]);
            json!([
                "c",
                x,
                y,
                w,
                h,
                clip,
                tile,
                gray,
                opacity,
                fixes(radii),
                source
            ])
        }
        Paint::Hole {
            rect: Rect { x, y, w, h },
            color,
            id,
        } => json!(["h", x, y, w, h, clip, hex(color), id]),
    }
}

/// A colour, or `{k: tag, cs: space, v: angle or sizes, c: colour, st: stops}`.
fn background_json(background: &Background) -> Value {
    match *background {
        Background::Solid(color) => json!(hex(color)),
        Background::Linear {
            oklab,
            angle,
            stops,
        } => {
            let space = u8::from(oklab);
            let stops = stops.map(|stop| json!([hex(stop.color), stop.at]));
            json!({"k": 1, "cs": space, "v": angle, "c": "#00000000", "st": stops})
        }
        Background::Slash {
            color,
            width,
            interval,
        } => json!({"k": 2, "v": [width, interval], "c": hex(color), "st": []}),
        Background::Checker { color, cell } => {
            json!({"k": 3, "v": cell, "c": hex(color), "st": []})
        }
    }
}

fn hex(Rgba { r, g, b, a }: Rgba) -> String {
    format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
}
