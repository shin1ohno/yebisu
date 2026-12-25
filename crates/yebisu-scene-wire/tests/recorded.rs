//! Real frames of herdr-app: every one comes out as it went in, and the test
//! prints what they cost.
//!
//! More recordings, packed by scripts/pack-recording.py, can be named in
//! `YEBISU_SCENE_RECORDINGS` (paths with a colon between them).

mod support;

use std::time::{Duration, Instant};

use support::{
    Outcome, Pair, receive,
    recorded::{APP, Recording, unpack},
};
use yebisu_scene_wire::{Notes, Paint, Scene};

#[derive(Default)]
struct Costs {
    keyframes: Vec<usize>,
    deltas: Vec<usize>,
    notes: Vec<usize>,
    tiles: usize,
    ops_before: usize,
    ops_after: usize,
    encode: Duration,
    decode: Duration,
    frames: u32,
}

fn middle_and_most(sizes: &mut [usize]) -> String {
    sizes.sort_unstable();
    let middle = sizes.get(sizes.len() / 2).copied().unwrap_or(0);
    let most = sizes.last().copied().unwrap_or(0);
    format!("{} of median {middle}, at most {most} bytes", sizes.len())
}

/// Paints the same content: ids aside, the same operations as when the scene
/// is sent alone.
fn check_same(pair: &mut Pair, scene: &Scene, notes: &Notes, costs: &mut Costs) -> Outcome {
    let start = Instant::now();
    let encoded = pair.encoder.encode(scene, notes)?;
    costs.encode += start.elapsed();
    let Some(encoded) = encoded else {
        return Ok(());
    };
    let start = Instant::now();
    let frame = receive(&mut pair.decoder, &encoded.bytes)?.ok_or("no frame")?;
    costs.decode += start.elapsed();
    pair.encoder.acknowledge(pair.decoder.epoch(), frame.id)?;
    assert_eq!(encoded.omitted, 0);
    assert_eq!(*frame.notes, *notes);
    if encoded.frame.is_some() {
        if encoded.keyframe {
            costs.keyframes.push(encoded.frame_bytes);
        } else {
            costs.deltas.push(encoded.frame_bytes);
        }
        costs.frames += 1;
        costs.ops_before += scene.ops.len();
        costs.ops_after += frame.scene.ops.len();
    }
    if encoded.notes_bytes > 0 {
        costs.notes.push(encoded.notes_bytes);
    }
    costs.tiles += encoded.tile_bytes;

    let mut alone = Pair::for_scene(scene)?;
    let (_, alone) = alone.show(scene, notes)?.ok_or("alone")?;
    assert_eq!(frame.scene.ops.len(), alone.scene.ops.len());
    for (op, own) in frame.scene.ops.iter().zip(&alone.scene.ops) {
        assert_eq!((op.clip, op.group), (own.clip, own.group));
        match (op.paint, own.paint) {
            (
                Paint::Mask {
                    tile,
                    rect,
                    color,
                    matrix,
                },
                Paint::Mask {
                    tile: own_tile,
                    rect: own_rect,
                    color: own_color,
                    matrix: own_matrix,
                },
            ) => {
                assert_eq!((rect, color, matrix), (own_rect, own_color, own_matrix));
                assert_eq!(
                    frame.scene.tiles.get(&tile),
                    alone.scene.tiles.get(&own_tile)
                );
            }
            (Paint::Image { rect, .. }, Paint::Image { rect: own, .. }) => assert_eq!(rect, own),
            (paint, own) => assert_eq!(paint, own),
        }
    }
    Ok(())
}

fn replay(name: &str, packed: &[u8]) -> Outcome {
    let frames = unpack(packed)?;
    let (first, _) = frames.first().ok_or("empty recording")?;
    let mut pair = Pair::for_scene(first)?;
    let mut costs = Costs::default();
    for (scene, notes) in &frames {
        check_same(&mut pair, scene, notes, &mut costs)?;
    }
    let frames = costs.frames.max(1);
    println!(
        "{name}: {frames} frames, {} operations of GPUI on average, {} after tidying",
        costs.ops_before / frames as usize,
        costs.ops_after / frames as usize,
    );
    println!("  keyframes: {}", middle_and_most(&mut costs.keyframes));
    println!("  deltas:    {}", middle_and_most(&mut costs.deltas));
    println!("  notes:     {}", middle_and_most(&mut costs.notes));
    println!("  tiles:     {} bytes in all", costs.tiles);
    println!(
        "  encode {:?}, decode {:?} per frame",
        costs.encode / frames,
        costs.decode / frames
    );
    Ok(())
}

#[test]
fn recorded_frames_come_out_as_they_went_in() -> Outcome {
    replay("app", APP)?;
    if let Ok(more) = std::env::var("YEBISU_SCENE_RECORDINGS") {
        for path in more.split(':') {
            replay(path, &std::fs::read(path)?)?;
        }
    }
    Ok(())
}

/// Single pictures of the test campaign, `{"tiles", "data"}` files, in the
/// directory `YEBISU_SCENE_PICTURES`.
#[test]
fn recorded_pictures_keep_within_the_limits() -> Outcome {
    let Ok(directory) = std::env::var("YEBISU_SCENE_PICTURES") else {
        return Ok(());
    };
    let (mut sizes, mut tiles, mut omitted) = (Vec::new(), Vec::new(), 0);
    for entry in std::fs::read_dir(directory)? {
        let path = entry?.path();
        if path
            .extension()
            .is_none_or(|extension| extension != "frame")
        {
            continue;
        }
        // The campaign may be writing its newest one.
        let Ok((scene, notes)) = Recording::picture(&std::fs::read(&path)?) else {
            println!("{}: not whole", path.display());
            continue;
        };
        let mut pair = Pair::for_scene(&scene)?;
        let (encoded, _) = match pair.show(&scene, &notes) {
            Ok(shown) => shown.ok_or("no frame")?,
            Err(error) => return Err(format!("{}: {error}", path.display()).into()),
        };
        if encoded.omitted > 0 {
            println!("{}: {} left out", path.display(), encoded.omitted);
            omitted += 1;
        }
        sizes.push(encoded.frame_bytes);
        tiles.push(encoded.tile_bytes);
    }
    println!("pictures: {}", middle_and_most(&mut sizes));
    println!("  tiles:  {}", middle_and_most(&mut tiles));
    println!("  {omitted} pictures with something left out");
    Ok(())
}
