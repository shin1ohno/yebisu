//! Scenes through encoder and decoder: what comes out looks like what went in,
//! and a delta gives exactly what a keyframe gives.

mod support;

use std::{
    collections::VecDeque,
    sync::Arc,
    time::{Duration, Instant},
};

use support::{
    Failure, Outcome, Pair, announce,
    generate::{self, Random, edit, empty, notes},
    raster::Picture,
    receive,
};
use yebisu_scene_wire::{
    Area, Budget, Error, Fix, Frame, FrameDecoder, FrameEncoder, HostControl, Notes, Op, Paint,
    PathShape, Rect, ResyncReason, Rgba, Scene, Tile, TileFormat, Update, Viewport,
    limits::MAX_UNACKNOWLEDGED,
};

const WIDTH: u16 = 160;
const HEIGHT: u16 = 120;

/// Operations with the content of their ids, so two epochs compare.
type Resolved = Vec<(Op, Option<Arc<Tile>>, Option<Arc<PathShape>>)>;

fn resolved(scene: &Scene) -> Resolved {
    let resolve = |op: &Op| {
        let mut op = *op;
        let (mut tile, mut path) = (None, None);
        match &mut op.paint {
            Paint::Mask { tile: id, .. } | Paint::Image { tile: id, .. } => {
                tile = scene.tiles.get(id).cloned();
                *id = 0;
            }
            Paint::Path { path: id, .. } => {
                path = scene.paths.get(id).cloned();
                *id = 0;
            }
            _ => {}
        }
        (op, tile, path)
    };
    scene.ops.iter().map(resolve).collect()
}

fn keyframe_of(scene: &Scene, notes: &Notes) -> Outcome<Option<Frame>> {
    let shown = Pair::for_scene(scene)?.show(scene, notes)?;
    let Some((encoded, frame)) = shown else {
        return Ok(None);
    };
    assert!(encoded.keyframe);
    Ok(Some(frame))
}

#[test]
fn every_operation_survives_the_wire() -> Outcome {
    let mut random = Random(7);
    for _ in 0..50 {
        let scene = generate::scene(&mut random, WIDTH, HEIGHT, 60)?;
        let notes = notes(&mut random, Area::window(WIDTH, HEIGHT));
        let frame = keyframe_of(&scene, &notes)?.ok_or("no frame")?;
        assert_eq!(*frame.notes, notes);
        let (before, after) = (Picture::of(&scene), Picture::of(&frame.scene));
        let difference = before.difference(&after);
        assert!(difference <= 1.0, "the picture changed by {difference}");
        // What came out is already tidy, so it goes through unchanged.
        let again = keyframe_of(&frame.scene, &notes)?.ok_or("no frame")?;
        assert!(resolved(&frame.scene) == resolved(&again.scene));
    }
    Ok(())
}

#[test]
fn operations_far_outside_the_window_keep_their_place() -> Outcome {
    // A long scrolled block: only its clip is near the window.
    let border = |rect: Rect| Paint::Quad {
        rect,
        background: yebisu_scene_wire::Background::Solid(Rgba::new(9, 9, 9, 255)),
        border: Rgba::new(1, 2, 3, 255),
        radii: [Fix::ZERO; 4],
        widths: [Fix::from_px(1.0); 4],
        dashed: false,
    };
    for rect in [
        Rect {
            x: -40_000,
            y: 0,
            w: 50_000,
            h: 9,
        },
        Rect {
            x: 0,
            y: -40_000,
            w: 9,
            h: 50_000,
        },
        Rect {
            x: 3,
            y: 0,
            w: 70_000,
            h: 9,
        },
        Rect {
            x: 3,
            y: -900_000,
            w: 9,
            h: 2_000_000,
        },
    ] {
        let mut scene = empty(WIDTH, HEIGHT);
        scene.ops.push(Op {
            clip: Area::window(WIDTH, HEIGHT),
            group: false,
            paint: border(rect),
        });
        let mut pair = Pair::for_scene(&scene)?;
        let (_, frame) = pair.show(&scene, &Notes::default())?.ok_or("frame")?;
        assert_eq!(frame.scene.ops, scene.ops);
    }
    Ok(())
}

#[test]
fn a_delta_equals_a_keyframe_on_random_edits() -> Outcome {
    let (mut deltas, mut copied, mut literal) = (0, 0, 0);
    for seed in 0..30 {
        let mut random = Random(seed);
        let mut scene = generate::scene(&mut random, WIDTH, HEIGHT, 150)?;
        let mut pair = Pair::for_scene(&scene)?;
        for _ in 0..60 {
            let notes = notes(&mut random, Area::window(WIDTH, HEIGHT));
            let shown = pair.show(&scene, &notes)?;
            let alone = keyframe_of(&scene, &notes)?;
            if let (Some((encoded, frame)), Some(alone)) = (shown, alone) {
                assert!(resolved(&frame.scene) == resolved(&alone.scene));
                assert_eq!(frame.notes, alone.notes);
                deltas += usize::from(!encoded.keyframe);
                copied += encoded.copied;
                literal += encoded.literal;
            }
            for _ in 0..1 + random.below(3) {
                edit(&mut random, &mut scene);
            }
        }
    }
    println!("{deltas} deltas, {copied} operations copied, {literal} sent");
    assert!(deltas > 1300, "only {deltas} deltas");
    assert!(copied > 5 * literal);
    Ok(())
}

#[test]
fn a_delta_refers_to_the_last_acknowledged_frame() -> Outcome {
    let mut random = Random(3);
    let mut scene = generate::scene(&mut random, WIDTH, HEIGHT, 100)?;
    let mut pair = Pair::for_scene(&scene)?;
    let notes = Notes::default();
    // Nothing acknowledged yet: the second frame stands alone too.
    let (_, first) = pair.send(&scene, &notes)?.ok_or("first")?;
    edit(&mut random, &mut scene);
    let (encoded, second) = pair.send(&scene, &notes)?.ok_or("second")?;
    assert!(encoded.keyframe);
    // The older one is acknowledged while the newer one is on its way.
    let first = first.ok_or("first")?;
    pair.encoder.acknowledge(1, first.id)?;
    for _ in 0..50 {
        edit(&mut random, &mut scene);
        let Some((encoded, frame)) = pair.send(&scene, &notes)? else {
            continue;
        };
        let frame = frame.ok_or("frame")?;
        let alone = keyframe_of(&scene, &notes)?.ok_or("alone")?;
        assert!(resolved(&frame.scene) == resolved(&alone.scene));
        assert!(!encoded.keyframe, "{} {}", encoded.copied, encoded.literal);
        // Always one behind.
        pair.encoder.acknowledge(1, frame.id - 1)?;
    }
    assert!(second.is_some());
    Ok(())
}

/// Shows every picture although their acknowledgements come `late` pictures late.
fn late(pair: &mut Pair, scenes: &[Scene], late: usize) -> Outcome<usize> {
    let mut waiting = VecDeque::new();
    let mut keyframes = 0;
    for scene in scenes {
        if waiting.len() > late {
            let oldest = waiting.pop_front().ok_or("none waits")?;
            pair.encoder.acknowledge(1, oldest)?;
        }
        let sent = pair.send(scene, &Notes::default())?;
        let Some((encoded, Some(frame))) = sent else {
            continue;
        };
        let alone = keyframe_of(scene, &Notes::default())?.ok_or("alone")?;
        assert!(resolved(&frame.scene) == resolved(&alone.scene));
        keyframes += usize::from(encoded.keyframe);
        waiting.push_back(frame.id);
    }
    Ok(keyframes)
}

/// Pictures that follow each other by small changes.
fn film(random: &mut Random, mut scene: Scene, count: usize) -> Vec<Scene> {
    let next = |_| {
        edit(random, &mut scene);
        scene.clone()
    };
    (0..count).map(next).collect()
}

#[test]
fn light_frames_go_ahead_of_their_acknowledgements() -> Outcome {
    let mut random = Random(29);
    let scene = generate::scene(&mut random, WIDTH, HEIGHT, 100)?;
    let mut pair = Pair::for_scene(&scene)?;
    let scenes = film(&mut random, scene, 400);
    let first = scenes.first().ok_or("no scene")?;
    pair.show(first, &Notes::default())?;
    let keyframes = late(&mut pair, &scenes, MAX_UNACKNOWLEDGED - 1)?;
    // Eight changes on, now and then little is left of the base.
    assert!(keyframes < 40, "{keyframes} of 400 stand alone");
    // One more than that has to wait, and is refused.
    let mut pair = Pair::for_scene(first)?;
    let mut sent = 0;
    for scene in &scenes {
        if !pair.encoder.is_ready() {
            let refused = pair.encoder.encode(scene, &Notes::default());
            assert!(matches!(refused, Err(Error::Busy)));
            break;
        }
        let shown = pair.send(scene, &Notes::default())?;
        sent += usize::from(shown.is_some());
    }
    assert_eq!(sent, MAX_UNACKNOWLEDGED);
    Ok(())
}

#[test]
fn heavy_frames_wait_after_two() -> Outcome {
    // Heavy by bytes: a new picture each time that deflate cannot shrink.
    let mut random = Random(31);
    let mut scene = generate::stage(&mut random, 200, 200)?;
    let mut pair = Pair::for_scene(&scene)?;
    let window = Area::window(200, 200);
    let mut sent = 0;
    while pair.encoder.is_ready() {
        let id = 100 + sent;
        let noise: Vec<u8> = (0..80 * 80 * 4).map(|_| random.next() as u8).collect();
        let tile = Tile::new(TileFormat::Bgra, 80, 80, noise)?;
        scene.tiles.insert(id, Arc::new(tile));
        scene.ops = vec![Op {
            clip: window,
            group: false,
            paint: Paint::Image {
                tile: id,
                rect: window.rect(),
                source: None,
                radii: [Fix::ZERO; 4],
                opacity: 255,
                gray: false,
            },
        }];
        pair.send(&scene, &Notes::default())?.ok_or("nothing new")?;
        sent += 1;
    }
    assert_eq!(sent, 2);

    // Heavy by what the client keeps: few bytes, very many operations.
    let mut scene = empty(800, 600);
    let fill = |at: usize| Op {
        clip: Area::window(800, 600),
        group: false,
        paint: Paint::Fill {
            rect: Rect {
                x: (at % 799) as i32,
                y: (at / 799) as i32,
                w: 1,
                h: 1,
            },
            color: Rgba::new(at as u8, (at >> 8) as u8, 3, 255),
        },
    };
    scene.ops = (0..50_000).map(fill).collect();
    let mut pair = Pair::for_scene(&scene)?;
    pair.show(&scene, &Notes::default())?;
    let mut scenes = Vec::new();
    for at in 0..12 {
        scene.ops.rotate_left(1);
        scene.ops.truncate(50_000 - at);
        scenes.push(scene.clone());
    }
    let mut small = 0;
    for next in scenes.iter().take(2) {
        assert!(pair.encoder.is_ready());
        let (encoded, _) = pair.send(next, &Notes::default())?.ok_or("nothing new")?;
        small = small.max(encoded.bytes.len());
    }
    assert!(small < 1000, "{small} bytes");
    assert!(!pair.encoder.is_ready());
    // The client still has every base that comes.
    pair.encoder.acknowledge(1, 3)?;
    let keyframes = late(&mut pair, scenes.get(2..).ok_or("no more")?, 1)?;
    assert_eq!(keyframes, 0);
    Ok(())
}

#[test]
fn an_unchanged_scene_sends_nothing_and_new_notes_send_only_notes() -> Outcome {
    let mut random = Random(5);
    let scene = generate::scene(&mut random, WIDTH, HEIGHT, 80)?;
    let mut pair = Pair::for_scene(&scene)?;
    let mut notes = notes(&mut random, Area::window(WIDTH, HEIGHT));
    let (_, frame) = pair.show(&scene, &notes)?.ok_or("frame")?;
    assert_eq!(pair.encoder.encode(&scene, &notes)?, None);
    notes.caret = Some(Area {
        x: 4,
        y: 5,
        w: 0,
        h: 20,
    });
    let encoded = pair.encoder.encode(&scene, &notes)?.ok_or("notes")?;
    assert_eq!(encoded.frame, None);
    assert_eq!(encoded.bytes.len(), encoded.notes_bytes);
    let again = receive(&mut pair.decoder, &encoded.bytes)?.ok_or("notes")?;
    assert_eq!(again.id, frame.id);
    assert!(Arc::ptr_eq(&again.scene, &frame.scene));
    assert_eq!(*again.notes, notes);
    assert!(pair.encoder.is_ready());
    Ok(())
}

#[test]
fn a_scrolled_list_is_a_few_bytes() -> Outcome {
    let mut random = Random(11);
    let mut scene = generate::stage(&mut random, 800, 600)?;
    let list = Area {
        x: 100,
        y: 50,
        w: 600,
        h: 500,
    };
    let row = |random: &mut Random, y: i32| -> Vec<Op> {
        (0..60)
            .map(|column| Op {
                clip: list,
                group: false,
                paint: Paint::Mask {
                    tile: 1 + random.below(8) as u32,
                    rect: Rect {
                        x: 100 + column * 10,
                        y,
                        w: 9,
                        h: 14,
                    },
                    color: Rgba::new(200, 200, 200, 255),
                    matrix: None,
                },
            })
            .collect()
    };
    scene.ops = (0..25)
        .flat_map(|at| row(&mut random, 50 + at * 20))
        .collect();
    let mut pair = Pair::for_scene(&scene)?;
    let (key, _) = pair.show(&scene, &Notes::default())?.ok_or("keyframe")?;
    for op in &mut scene.ops {
        generate::move_by(&mut op.paint, 0, -20);
    }
    scene.ops.extend(row(&mut random, 50 + 24 * 20));
    let (delta, _) = pair.show(&scene, &Notes::default())?.ok_or("delta")?;
    println!(
        "keyframe {} bytes, one row further {} bytes",
        key.frame_bytes, delta.frame_bytes
    );
    // The row that left is gone, the new one is sent.
    assert_eq!(delta.copied + delta.literal, 25 * 60);
    assert!(delta.literal <= 60);
    assert!(delta.frame_bytes * 10 < key.frame_bytes);
    Ok(())
}

#[test]
fn two_windows_share_tiles_but_not_lists() -> Outcome {
    let mut random = Random(13);
    let mut one = generate::scene(&mut random, WIDTH, HEIGHT, 90)?;
    let mut two = Scene {
        window: 2,
        width: 90,
        height: 60,
        ..one.clone()
    };
    let mut pair = Pair::for_scene(&one)?;
    support::open(&mut pair.decoder, 2)?;
    pair.encoder.set_main(1);
    let notes = Notes::default();
    let mut tile_bytes = Vec::new();
    for _ in 0..30 {
        for scene in [&mut one, &mut two] {
            if let Some((encoded, frame)) = pair.show(scene, &notes)? {
                let alone = keyframe_of(scene, &notes)?.ok_or("alone")?;
                assert!(resolved(&frame.scene) == resolved(&alone.scene));
                assert_eq!(frame.scene.window, scene.window);
                tile_bytes.push(encoded.tile_bytes);
            }
            edit(&mut random, scene);
        }
    }
    // The second window found the tiles of the first.
    assert!(tile_bytes.first() > tile_bytes.get(1));
    pair.encoder.close(2);
    Ok(())
}

#[test]
fn old_tiles_leave_when_the_budget_is_used_up() -> Outcome {
    let viewport = Viewport {
        width: WIDTH,
        height: HEIGHT,
        scale: 1.0,
    };
    let budget = Budget {
        tiles: 20,
        tile_bytes: 20 * 64,
        paths: 6,
        path_segments: 60,
    };
    let mut decoder = FrameDecoder::new(viewport)?;
    support::open(&mut decoder, 1)?;
    let mut encoder = FrameEncoder::with_budget(1, viewport, budget)?;
    let mut random = Random(17);
    let (mut living, mut dropped) = (0_usize, 0_usize);
    for step in 0..200_u32 {
        let mut scene = empty(WIDTH, HEIGHT);
        // Five new tiles and a new path in every frame, five from the last one.
        for id in step * 5..step * 5 + 10 {
            let bytes: Vec<u8> = id.to_le_bytes().repeat(16);
            let format = TileFormat::Coverage;
            scene
                .tiles
                .insert(id, Arc::new(Tile::new(format, 8, 8, bytes)?));
            scene.ops.push(Op {
                clip: Area::window(WIDTH, HEIGHT),
                group: false,
                paint: Paint::Mask {
                    tile: id,
                    rect: Rect {
                        x: random.range(0, 100),
                        y: 1,
                        w: 8,
                        h: 8,
                    },
                    color: Rgba::new(1, 2, 3, 255),
                    matrix: None,
                },
            });
        }
        scene
            .paths
            .insert(1, Arc::new(generate::shape(&mut random)?));
        scene.ops.push(Op {
            clip: Area::window(WIDTH, HEIGHT),
            group: true,
            paint: Paint::Path {
                path: 1,
                x: 5,
                y: 5,
                background: yebisu_scene_wire::Background::Solid(Rgba::new(9, 9, 9, 255)),
            },
        });
        let encoded = encoder.encode(&scene, &Notes::default())?.ok_or("frame")?;
        for message in support::messages(&encoded.bytes)? {
            match decoder.apply(&message)? {
                Update::Tiles(tiles) => living += tiles.len(),
                Update::Dropped { tiles, .. } => {
                    living -= tiles.len();
                    dropped += tiles.len();
                }
                Update::Frame(frame) => {
                    assert_eq!(resolved(&frame.scene).len(), 11);
                    assert_eq!(frame.scene.tiles.len(), 10);
                    encoder.acknowledge(1, frame.id)?;
                }
                _ => {}
            }
            assert!(living <= budget.tiles);
        }
    }
    println!("{dropped} tiles dropped, {living} left");
    assert!(dropped > 900);
    Ok(())
}

#[test]
fn tiles_that_any_window_shows_stay() -> Outcome {
    let viewport = Viewport {
        width: WIDTH,
        height: HEIGHT,
        scale: 1.0,
    };
    let budget = Budget {
        tiles: 8,
        ..Budget::default()
    };
    let scene_of = |window: u32, ids: std::ops::Range<u32>| -> Outcome<Scene> {
        let mut scene = Scene {
            window,
            ..empty(WIDTH, HEIGHT)
        };
        for id in ids {
            let format = TileFormat::Coverage;
            let bytes: Vec<u8> = id.to_le_bytes().to_vec();
            let tile = Tile::new(format, 2, 2, bytes)?;
            scene.tiles.insert(id, Arc::new(tile));
            scene.ops.push(Op {
                clip: Area::window(WIDTH, HEIGHT),
                group: false,
                paint: Paint::Mask {
                    tile: id,
                    rect: Rect {
                        x: 9,
                        y: 9,
                        w: 2,
                        h: 2,
                    },
                    color: Rgba::new(9, 9, 9, 255),
                    matrix: None,
                },
            });
        }
        Ok(scene)
    };
    let mut decoder = FrameDecoder::new(viewport)?;
    support::open(&mut decoder, 1)?;
    support::open(&mut decoder, 2)?;
    let mut encoder = FrameEncoder::with_budget(1, viewport, budget)?;
    let mut send = |encoder: &mut FrameEncoder, scene: &Scene| -> Outcome {
        let encoded = encoder.encode(scene, &Notes::default())?.ok_or("frame")?;
        // Dropping a tile that a window shows would be refused here.
        let frame = receive(&mut decoder, &encoded.bytes)?.ok_or("frame")?;
        Ok(encoder.acknowledge(1, frame.id)?)
    };
    let still = scene_of(2, 1000..1003)?;
    send(&mut encoder, &still)?;
    for step in 0..30 {
        send(&mut encoder, &scene_of(1, step * 2..step * 2 + 2)?)?;
    }
    // Long unused, but never sent again: the other window kept them alive.
    assert_eq!(encoder.encode(&still, &Notes::default())?, None);
    // Five more would need the place of the three.
    let failed = encoder.encode(&scene_of(1, 500..506)?, &Notes::default());
    assert!(matches!(failed, Err(Error::Limit { what: "tiles", .. })));
    send(&mut encoder, &scene_of(1, 500..503)?)?;
    Ok(())
}

#[test]
fn a_scene_above_the_budget_fails_and_changes_nothing() -> Outcome {
    let viewport = Viewport {
        width: WIDTH,
        height: HEIGHT,
        scale: 2.0,
    };
    let budget = Budget {
        paths: 2,
        ..Budget::default()
    };
    let mut random = Random(19);
    let mut full = generate::stage(&mut random, WIDTH, HEIGHT)?;
    let window = Area::window(WIDTH, HEIGHT);
    let path = |path| Op {
        clip: window,
        group: true,
        paint: Paint::Path {
            path,
            x: 1,
            y: 1,
            background: yebisu_scene_wire::Background::Solid(Rgba::new(1, 1, 1, 255)),
        },
    };
    let mask = Op {
        clip: window,
        group: false,
        paint: Paint::Mask {
            tile: 1,
            rect: Rect {
                x: 1,
                y: 1,
                w: 6,
                h: 14,
            },
            color: Rgba::new(1, 1, 1, 255),
            matrix: None,
        },
    };
    full.ops = vec![mask, path(1), path(2), path(3)];
    let mut encoder = FrameEncoder::with_budget(1, viewport, budget)?;
    let failed = encoder.encode(&full, &Notes::default());
    assert!(matches!(failed, Err(Error::Limit { what: "paths", .. })));
    // The tile of the failed scene is still sent with the next one.
    full.ops.pop();
    let encoded = encoder.encode(&full, &Notes::default())?.ok_or("frame")?;
    assert!(encoded.tile_bytes > 0);
    let mut decoder = FrameDecoder::new(viewport)?;
    support::open(&mut decoder, 1)?;
    let frame = receive(&mut decoder, &encoded.bytes)?.ok_or("frame")?;
    assert_eq!(frame.scene.ops.len(), 3);
    Ok(())
}

#[test]
fn a_new_epoch_starts_empty_on_both_sides() -> Outcome {
    let mut random = Random(23);
    let mut scene = generate::scene(&mut random, WIDTH, HEIGHT, 90)?;
    let mut pair = Pair::for_scene(&scene)?;
    let notes = Notes::default();
    pair.show(&scene, &notes)?;
    edit(&mut random, &mut scene);
    let late = pair.encoder.encode(&scene, &notes)?.ok_or("late")?;
    pair.decoder.resync(ResyncReason::LostState)?;
    // What was on its way is ignored without a complaint.
    assert_eq!(receive(&mut pair.decoder, &late.bytes)?, None);
    let epoch = pair.decoder.epoch();
    pair.encoder.restart(epoch, pair.decoder.viewport())?;
    // An acknowledgement of the old epoch does no harm.
    pair.encoder.acknowledge(1, 1)?;
    let (encoded, frame) = pair.show(&scene, &notes)?.ok_or("frame")?;
    assert!(encoded.keyframe && encoded.tile_bytes > 0);
    let alone = keyframe_of(&scene, &notes)?.ok_or("alone")?;
    assert!(resolved(&frame.scene) == resolved(&alone.scene));

    // Another size: scenes of the old one are refused by the encoder.
    let viewport = Viewport {
        width: 100,
        height: 80,
        scale: 2.0,
    };
    let epoch = pair.decoder.begin(viewport)?;
    pair.encoder.set_main(1);
    pair.encoder.restart(epoch, viewport)?;
    assert!(matches!(
        pair.encoder.encode(&scene, &notes),
        Err(Error::Viewport)
    ));
    (scene.width, scene.height) = (100, 80);
    let (_, frame) = pair.show(&scene, &notes)?.ok_or("frame")?;
    assert_eq!((frame.scene.width, frame.scene.height), (100, 80));
    Ok(())
}

#[test]
fn both_sides_work_on_their_own_threads() {
    fn moves<T: Send>() {}
    fn is_shared<T: Send + Sync>() {}
    moves::<FrameEncoder>();
    moves::<FrameDecoder>();
    is_shared::<Frame>();
}

#[test]
fn equal_input_gives_equal_bytes() -> Outcome {
    let run = || -> Result<Vec<u8>, Failure> {
        let mut random = Random(29);
        let mut scene = generate::scene(&mut random, WIDTH, HEIGHT, 90)?;
        let mut pair = Pair::for_scene(&scene)?;
        let mut bytes = Vec::new();
        for _ in 0..10 {
            if let Some((encoded, _)) = pair.show(&scene, &Notes::default())? {
                bytes.extend(encoded.bytes);
            }
            edit(&mut random, &mut scene);
        }
        Ok(bytes)
    };
    assert!(run()? == run()?);
    Ok(())
}

/// What was changed in many places is found within a moment although only the
/// first of them can be told as changes.
#[test]
fn many_changes_far_apart_take_no_time() -> Outcome {
    let dot = |at: usize, shade: u8| Op {
        clip: Area::window(WIDTH, HEIGHT),
        group: false,
        paint: Paint::Fill {
            rect: Rect::from_edges((at % 150) as i32, 0, (at % 150) as i32 + 1, 1),
            color: Rgba::new((at >> 8) as u8, at as u8, shade, 255),
        },
    };
    let mut scene = empty(WIDTH, HEIGHT);
    scene.ops = (0..65_000).map(|at| dot(at, 0)).collect();
    let mut pair = Pair::for_scene(&scene)?;
    pair.show(&scene, &Notes::default())?.ok_or("first")?;
    for (at, op) in scene.ops.iter_mut().enumerate().take(9_000).step_by(4) {
        *op = dot(at, 1);
    }
    let start = Instant::now();
    let (encoded, frame) = pair.show(&scene, &Notes::default())?.ok_or("second")?;
    // It took minutes in a build for tests, 23 s in one for release.
    assert!(
        start.elapsed() < Duration::from_secs(15),
        "{:?}",
        start.elapsed()
    );
    assert!(!encoded.keyframe || encoded.copied == 0);
    assert_eq!(frame.scene.ops, scene.ops);
    Ok(())
}

/// Both sides know of every window whether it has to fill the client, the ones
/// below others included.
#[test]
fn every_large_window_has_the_asked_size() -> Outcome {
    let viewport = Viewport {
        width: WIDTH,
        height: HEIGHT,
        scale: 1.0,
    };
    let small = Viewport {
        width: WIDTH / 2,
        ..viewport
    };
    let scene = |window: u32, width: u16| Scene {
        window,
        ..empty(width, HEIGHT)
    };
    let mut pair = Pair::new(viewport)?;
    for window in [1, 2] {
        pair.encoder.set_main(window);
        announce(&mut pair.decoder, window, true)?;
        pair.show(&scene(window, WIDTH), &Notes::default())?;
    }
    // The upper one closes; a picture of the old size is on its way.
    pair.encoder.close(2);
    let closed = HostControl::Closed { win: 2 };
    receive(&mut pair.decoder, &closed.to_bytes(1)?)?;
    pair.decoder.begin(small)?;
    pair.encoder.restart(pair.decoder.epoch(), small)?;
    let old = pair.encoder.encode(&scene(1, WIDTH), &Notes::default());
    assert!(matches!(old, Err(Error::Viewport)));
    pair.show(&scene(1, WIDTH / 2), &Notes::default())?
        .ok_or("the new size")?;
    Ok(())
}
