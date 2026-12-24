//! Frames recorded from the prototype's JSON lines, as scenes. The fixture is
//! made by scripts/pack-recording.py.

use std::{collections::HashMap, sync::Arc};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use miniz_oxide::inflate::decompress_to_vec;
use serde_json::Value;
use yebisu_scene_wire::{
    Area, Background, Fix, Inset, Kinds, Matrix, Notes, Op, Paint, Rect, Region, Rgba, Scene, Stop,
    TextLine, Tile, TileFormat,
};

use super::Outcome;

/// The app itself in the sandbox's made-up world: opening, taps, a spinner,
/// scrolling lists and a terminal.
pub const APP: &[u8] = include_bytes!("../fixtures/app.jsonl.deflate");

pub fn unpack(packed: &[u8]) -> Outcome<Vec<(Scene, Notes)>> {
    let lines = decompress_to_vec(packed).map_err(|error| format!("{error:?}"))?;
    let mut reader = Recording::default();
    let mut ops: Vec<Value> = Vec::new();
    let mut notes = Value::Null;
    let mut frames = Vec::new();
    for line in lines
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
    {
        let mut line: Value = serde_json::from_slice(line)?;
        let count = |key: &str| line[key].as_u64().unwrap_or(0) as usize;
        let (keep, end) = (count("keep"), count("end"));
        let mut next = ops.get(..keep).ok_or("keep")?.to_vec();
        next.append(line["ops"].as_array_mut().ok_or("ops")?);
        next.extend_from_slice(ops.get(ops.len() - end..).ok_or("end")?);
        ops = next;
        if !line["notes"].is_null() {
            notes = line["notes"].take();
        }
        reader.tiles(&line["tiles"])?;
        frames.push(reader.scene(&line, &ops, &notes)?);
    }
    Ok(frames)
}

/// Whole lines as the prototype sent them, or a stored picture of one.
#[derive(Default)]
pub struct Recording {
    tiles: HashMap<u32, Arc<Tile>>,
}

fn number(value: &Value) -> f32 {
    value.as_f64().unwrap_or(0.0) as f32
}

fn numbers<const N: usize>(value: &Value) -> [f32; N] {
    std::array::from_fn(|at| number(&value[at]))
}

fn rect(values: [f32; 4]) -> Rect {
    let [x, y, w, h] = values;
    Rect::from_edges(
        x.round() as i32,
        y.round() as i32,
        (x + w).round() as i32,
        (y + h).round() as i32,
    )
}

fn color(value: &Value) -> Rgba {
    let text = value.as_str().unwrap_or("#00000000");
    let byte = |at: usize| {
        text.get(at..at + 2)
            .and_then(|hex| u8::from_str_radix(hex, 16).ok())
            .unwrap_or(0)
    };
    Rgba::new(byte(1), byte(3), byte(5), byte(7))
}

fn background(value: &Value) -> Background {
    if value.is_string() {
        return Background::Solid(color(value));
    }
    let tag = value["k"].to_string();
    let size = number(&value["v"]);
    if tag.contains("Gradient") || tag == "1" {
        let stop = |at: usize| Stop {
            color: color(&value["st"][at][0]),
            at: number(&value["st"][at][1]),
        };
        return Background::Linear {
            oklab: value["cs"].to_string().contains("Oklab") || value["cs"] == 1,
            angle: size,
            stops: [stop(0), stop(1)],
        };
    }
    let own = color(&value["c"]);
    if tag.contains("Slash") || tag == "2" {
        return Background::Slash {
            color: own,
            width: size / 65535.0 / 255.0,
            interval: size % 65535.0 / 255.0,
        };
    }
    Background::Checker {
        color: own,
        cell: size,
    }
}

impl Recording {
    /// `[[id, kind, width, height, base64], ...]`
    pub fn tiles(&mut self, tiles: &Value) -> Outcome {
        for tile in tiles.as_array().into_iter().flatten() {
            let id = u32::try_from(tile[0].as_u64().ok_or("tile id")?)?;
            if let Some(tile) = Self::tile(tile)? {
                self.tiles.insert(id, tile);
            }
        }
        Ok(())
    }

    /// `[id, kind, width, height, base64]`; `None` for one without pixels.
    fn tile(tile: &Value) -> Outcome<Option<Arc<Tile>>> {
        let side = |at: usize| u32::try_from(tile[at].as_u64().unwrap_or(0));
        let (width, height) = (side(2)?, side(3)?);
        if width == 0 || height == 0 {
            return Ok(None);
        }
        let format = match tile[1].as_str() {
            Some("m") => TileFormat::Coverage,
            _ => TileFormat::Bgra,
        };
        let bytes = STANDARD.decode(tile[4].as_str().ok_or("tile bytes")?)?;
        let (tile, _) = Tile::shrunk(format, width, height, &bytes)?;
        Ok(Some(Arc::new(tile)))
    }

    /// One stored picture of the test campaign: `{"tiles": packed, "data":
    /// packed}`; its operations name tiles by place in the list.
    pub fn picture(file: &[u8]) -> Outcome<(Scene, Notes)> {
        let file: Value = serde_json::from_slice(file)?;
        let part = |key: &str| -> Outcome<Value> {
            let packed = STANDARD.decode(file[key].as_str().ok_or("packed part")?)?;
            let bytes = decompress_to_vec(&packed).map_err(|error| format!("{error:?}"))?;
            Ok(serde_json::from_slice(&bytes)?)
        };
        let mut recording = Self::default();
        for (id, tile) in part("tiles")?.as_array().ok_or("tiles")?.iter().enumerate() {
            let fields = tile.as_array().ok_or("tile")?;
            let with_id = Value::from_iter([Value::from(id)].iter().chain(fields).cloned());
            if let Some(tile) = Self::tile(&with_id)? {
                recording.tiles.insert(u32::try_from(id)?, tile);
            }
        }
        let data = part("data")?;
        let ops = data["ops"].as_array().ok_or("ops")?;
        recording.scene(&data, ops, &Value::Null)
    }

    /// `frame` has `w`, `h` in points and `s`.
    pub fn scene(
        &mut self,
        frame: &Value,
        ops: &[Value],
        notes: &Value,
    ) -> Outcome<(Scene, Notes)> {
        let scale = number(&frame["s"]);
        let side = |key: &str| (number(&frame[key]) * scale).round() as u16;
        let window = Area::window(side("w"), side("h"));
        let mut kind = "";
        let ops = ops.iter().map(|op| {
            let letter = op[0].as_str().unwrap_or("");
            let group = std::mem::replace(&mut kind, letter) != letter;
            let [x, y, w, h] = numbers::<4>(&op[5]);
            Op {
                clip: Area::snapped([x, y, x + w, y + h], window),
                group,
                paint: self.paint(letter, op),
            }
        });
        let ops: Vec<Op> = ops.collect();
        let point = |value: &Value| {
            let [x, y, w, h] = numbers::<4>(value).map(|value| value * scale);
            Area::snapped([x, y, x + w, y + h], window)
        };
        let regions = notes["r"].as_array().into_iter().flatten();
        let lines = notes["t"].as_array().into_iter().flatten();
        let notes = Notes {
            regions: regions
                .map(|region| Region {
                    area: point(&region[0]),
                    kinds: Kinds(region[1].as_u64().unwrap_or(0) as u16),
                })
                .collect(),
            lines: lines
                .map(|line| TextLine {
                    area: point(&line[0]),
                    text: line[1].as_str().unwrap_or("").to_owned(),
                })
                .collect(),
            caret: None,
            accepts_text: true,
        };
        let scene = Scene {
            window: 1,
            width: window.w,
            height: window.h,
            scale,
            ops,
            tiles: self.tiles.clone(),
            paths: HashMap::new(),
        };
        Ok((scene, notes))
    }

    fn paint(&self, letter: &str, op: &Value) -> Paint {
        let bounds = numbers::<4>(&Value::from_iter((1..5).map(|at| op[at].clone())));
        let own = rect(bounds);
        let fixes = |value: &Value| numbers::<4>(value).map(Fix::from_px);
        let id = op[6].as_u64().unwrap_or(0) as u32;
        match letter {
            "q" => Paint::Quad {
                rect: own,
                background: background(&op[6]),
                border: color(&op[7]),
                radii: fixes(&op[8]),
                widths: fixes(&op[9]),
                dashed: op[10] == 1,
            },
            "s" => {
                let radii = fixes(&op[7]);
                let inset = op[9] == 1;
                let shape = if op[10].is_array() {
                    rect(numbers(&op[10]))
                } else {
                    own
                };
                let shape_radii = if op[11].is_array() {
                    fixes(&op[11])
                } else {
                    radii
                };
                Paint::Shadow {
                    shape,
                    radii: shape_radii,
                    sigma: Fix::from_px(number(&op[6])),
                    color: color(&op[8]),
                    inset: inset.then_some(Inset { rect: own, radii }),
                }
            }
            "u" => Paint::Line {
                x: own.x,
                y: own.y,
                width: own.w,
                thickness: number(&op[7]) as u16,
                color: color(&op[6]),
                wavy: op[8] == 1,
            },
            "c" => Paint::Image {
                tile: id,
                rect: own,
                source: None,
                radii: fixes(&op[9]),
                opacity: (number(&op[8]) * 255.0).round() as u8,
                gray: op[7] == 1,
            },
            // The prototype sends a path as its mask; a gradient on it
            // becomes the colour of the first stop here.
            "p" => Paint::Mask {
                tile: id,
                rect: own,
                color: match background(&op[7]) {
                    Background::Solid(color) => color,
                    Background::Linear {
                        stops: [stop, _], ..
                    } => stop.color,
                    Background::Slash { color, .. } | Background::Checker { color, .. } => color,
                },
                matrix: None,
            },
            _ => {
                let matrix = op[8].is_array().then(|| {
                    let [xx, xy, yx, yy, tx, ty] = numbers::<6>(&op[8]);
                    Matrix::from_window([xx, xy, yx, yy], [tx, ty], [own.x, own.y])
                });
                Paint::Mask {
                    tile: id,
                    rect: own,
                    color: color(&op[7]),
                    matrix,
                }
            }
        }
    }
}
