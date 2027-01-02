//! Writes a recording that yebisu plays back without a host: one line of JSON
//! with the size, then the bytes of a host (yebisu's remote_scene/replay.rs).
//! And what some points of a picture must look like, for a check that has only a
//! screenshot.

use serde_json::json;
use yebisu_scene_wire::{
    Background, Fix, FrameEncoder, HostControl, Notes, Op, Paint, Rgba, Scene, Viewport,
};

use super::Outcome;

/// All pictures must have the size of the first.
pub fn recording(frames: &[(Scene, Notes)]) -> Outcome<Vec<u8>> {
    let (first, _) = frames.first().ok_or("no frames")?;
    let viewport = Viewport {
        width: first.width,
        height: first.height,
        scale: first.scale,
    };
    let size = json!({
        "width": viewport.width, "height": viewport.height, "scale": viewport.scale,
    });
    let mut out = format!("{size}\n").into_bytes();
    let mut encoder = FrameEncoder::new(1, viewport)?;
    encoder.set_main(first.window);
    let window = HostControl::Window {
        win: first.window,
        title: "Recording".to_owned(),
        main: true,
    };
    out.extend(window.to_bytes(1)?);
    for (scene, notes) in frames {
        let encoded = encoder.encode(scene, notes)?.ok_or("two equal pictures")?;
        out.extend(&encoded.bytes);
        if let Some(frame) = encoded.frame {
            encoder.acknowledge(1, frame)?;
        }
    }
    Ok(out)
}

/// Whether a pixel and its neighbours are in a rectangle, or none of them is.
/// `None` in between.
fn within(x: i64, y: i64, [left, top, right, bottom]: [i64; 4]) -> Option<bool> {
    const NEAR: i64 = 3;
    let inside = |by: i64| x >= left + by && x < right - by && y >= top + by && y < bottom - by;
    match (inside(NEAR), inside(-NEAR)) {
        (true, _) => Some(true),
        (_, false) => Some(false),
        _ => None,
    }
}

fn most(lengths: [Fix; 4]) -> i64 {
    lengths
        .iter()
        .fold(0.0, |most: f32, own| most.max(own.px()))
        .ceil() as i64
}

/// The colour of a pixel, where nothing but plain areas is there: no text, no
/// picture, no edge near it.
fn plain(scene: &Scene, x: i64, y: i64) -> Option<Rgba> {
    let mut color = [0.0_f32; 3];
    for Op { clip, paint, .. } in &scene.ops {
        let edges = |rect: yebisu_scene_wire::Rect, by: i64| {
            [
                i64::from(rect.x) + by,
                i64::from(rect.y) + by,
                rect.right() - by,
                rect.bottom() - by,
            ]
        };
        if !within(x, y, edges(clip.rect(), 0))? {
            continue;
        }
        let (ink, hit) = match *paint {
            Paint::Fill { rect, color } => (color, within(x, y, edges(rect, 0))?),
            Paint::Quad {
                rect,
                background: Background::Solid(color),
                radii,
                widths,
                ..
            } => {
                let hit = within(x, y, edges(rect, 0))?;
                let inner = edges(rect, most(widths).max(most(radii)));
                if hit && within(x, y, inner) != Some(true) {
                    return None;
                }
                (color, hit)
            }
            Paint::Quad { rect, .. }
            | Paint::Image { rect, .. }
            | Paint::Hole { rect, .. }
            | Paint::Mask {
                rect, matrix: None, ..
            } => {
                if within(x, y, edges(rect, 0))? {
                    return None;
                }
                continue;
            }
            // What they touch is not worked out here.
            Paint::Mask { rect, .. } | Paint::Shadow { shape: rect, .. } => {
                if within(x, y, edges(rect, -160)) != Some(false) {
                    return None;
                }
                continue;
            }
            Paint::Line { y: top, .. } => {
                if (y - i64::from(top)).abs() < 16 {
                    return None;
                }
                continue;
            }
            Paint::Path { .. } => return None,
        };
        if hit {
            let alpha = f32::from(ink.a) / 255.0;
            for (own, new) in color.iter_mut().zip([ink.r, ink.g, ink.b]) {
                *own += (f32::from(new) - *own) * alpha;
            }
        }
    }
    let [r, g, b] = color.map(|channel| channel.round() as u8);
    Some(Rgba::new(r, g, b, 255))
}

/// Points on a grid that have one certain colour.
pub fn probes(scene: &Scene, step: usize) -> Vec<(u16, u16, Rgba)> {
    let columns = (step / 2..usize::from(scene.width)).step_by(step);
    columns
        .flat_map(|x| {
            (step / 2..usize::from(scene.height))
                .step_by(step)
                .map(move |y| (x, y))
        })
        .filter_map(|(x, y)| Some((x as u16, y as u16, plain(scene, x as i64, y as i64)?)))
        .collect()
}
