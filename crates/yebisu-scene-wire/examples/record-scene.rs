//! Makes the recording for scripts/ios/remote-scene-check.py from the fixture of
//! real frames:
//!
//! ```text
//! record-scene <out.scene> <out.json>
//! ```
//!
//! The second file has what the check needs to judge screenshots: colours at
//! points of each picture.

#[path = "../tests/support/mod.rs"]
mod support;

use serde_json::json;
use support::{Outcome, record, recorded};

/// Points between two probes, in device pixels.
const STEP: usize = 73;

fn main() -> Outcome {
    let mut arguments = std::env::args().skip(1);
    let usage = "record-scene <out.scene> <out.json>";
    let (scene, truth) = (
        arguments.next().ok_or(usage)?,
        arguments.next().ok_or(usage)?,
    );
    let mut all = recorded::unpack(recorded::APP)?;
    // The app, a list that has scrolled, and a terminal.
    let last = all.pop().ok_or("no frames")?;
    let middle = all.swap_remove(all.len() / 2);
    let first = all.swap_remove(0);
    let frames = [first, middle, last];
    std::fs::write(&scene, record::recording(&frames)?)?;
    let pictures: Vec<_> = frames
        .iter()
        .map(|(scene, _)| {
            let probes: Vec<_> = record::probes(scene, STEP)
                .into_iter()
                .map(|(x, y, color)| json!([x, y, color.r, color.g, color.b]))
                .collect();
            json!({"operations": scene.ops.len(), "probes": probes})
        })
        .collect();
    let (scene, _) = &frames[0];
    let known = json!({
        "width": scene.width, "height": scene.height, "scale": scene.scale,
        "pictures": pictures,
    });
    std::fs::write(&truth, format!("{known}\n"))?;
    let count = |picture: &serde_json::Value| picture["probes"].as_array().map_or(0, Vec::len);
    let counts: Vec<_> = pictures.iter().map(count).collect();
    println!("{} pictures, {counts:?} probes", pictures.len());
    Ok(())
}
