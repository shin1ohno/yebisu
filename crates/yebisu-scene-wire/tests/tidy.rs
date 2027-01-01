//! What the encoder repairs, leaves out or refuses, so that a frame of a mod
//! is never refused as a whole; and the helpers around it.

mod support;

use std::sync::Arc;

use serde_json::Value;
use support::{
    Outcome, Pair,
    generate::{self, Random, empty},
    recorded::Recording,
};
use yebisu_scene_wire::{
    Area, Background, Contour, Error, Fix, Frame, Kinds, Matrix, Notes, Op, Paint, PathShape, Rect,
    Region, Rgba, Scene, Segment, Stop, TextLine, Tile, TileFormat,
    limits::{
        MAX_LINE_BYTES, MAX_LINES, MAX_MASKS, MAX_NOTES_MESSAGE, MAX_OPERATIONS,
        MAX_PAINTED_SEGMENTS, MAX_PAINTED_WINDOWS, MAX_PATH_SEGMENTS, MAX_REGIONS,
        MAX_SHADOW_WINDOWS, MAX_TILE_PIXELS, MAX_TINTED_MASKS, MIN_STOP_DISTANCE,
    },
};

const WINDOW: Area = Area {
    x: 0,
    y: 0,
    w: 100,
    h: 80,
};
const RED: Rgba = Rgba::new(255, 0, 0, 255);
const BOX: Rect = Rect {
    x: 10,
    y: 10,
    w: 20,
    h: 14,
};

fn on_window(paint: Paint) -> Op {
    Op {
        clip: WINDOW,
        group: false,
        paint,
    }
}

/// A scene of these operations, with tile 1 for masks and tile 12 for pictures.
fn scene_of(paints: impl IntoIterator<Item = Paint>) -> Outcome<Scene> {
    let mut scene = generate::stage(&mut Random(1), WINDOW.w, WINDOW.h)?;
    scene.ops = paints.into_iter().map(on_window).collect();
    Ok(scene)
}

fn shown(scene: &Scene) -> Outcome<(usize, Frame)> {
    let shown = Pair::for_scene(scene)?.show(scene, &Notes::default())?;
    let (encoded, frame) = shown.ok_or("no frame")?;
    Ok((encoded.omitted, frame))
}

fn quad(background: Background) -> Paint {
    Paint::Quad {
        rect: BOX,
        background,
        border: Rgba::default(),
        radii: [Fix::from_px(3.0); 4],
        widths: [Fix::ZERO; 4],
        dashed: false,
    }
}

fn mask(tile: u32, matrix: Option<Matrix>) -> Paint {
    Paint::Mask {
        tile,
        rect: BOX,
        color: RED,
        matrix,
    }
}

#[test]
fn backgrounds_a_painter_could_not_divide_by_are_repaired() -> Outcome {
    let stop = |at| Stop { color: RED, at };
    let linear = |from, to| Background::Linear {
        oklab: false,
        angle: 90.0,
        stops: [stop(from), stop(to)],
    };
    for at in [0.0, 0.5, 1.0, 1000.0, -1000.0] {
        let (omitted, frame) = shown(&scene_of([quad(linear(at, at))])?)?;
        assert_eq!((omitted, frame.scene.ops.len()), (0, 1));
        let background = frame.scene.ops.first().map(|op| op.paint);
        let Some(Paint::Quad {
            background: Background::Linear { stops: [a, b], .. },
            ..
        }) = background
        else {
            return Err("no gradient".into());
        };
        assert!((b.at - a.at).abs() >= MIN_STOP_DISTANCE && (b.at - a.at).abs() < 0.01);
    }
    let color = RED;
    for fine in [
        Background::Slash {
            color,
            width: 0.2,
            interval: 0.3,
        },
        Background::Slash {
            color,
            width: 5000.0,
            interval: 5000.0,
        },
        Background::Checker { color, cell: 0.0 },
        Background::Checker { color, cell: 1e30 },
    ] {
        let (omitted, frame) = shown(&scene_of([quad(fine)])?)?;
        assert_eq!((omitted, frame.scene.ops.len()), (0, 1), "{fine:?}");
    }
    Ok(())
}

#[test]
fn what_paints_nothing_is_not_sent() -> Outcome {
    let flat = Matrix {
        linear: [0.0; 4],
        translation: [5.0, 5.0],
    };
    let clear = Rgba::new(255, 0, 0, 0);
    let outside = Rect { x: 200, ..BOX };
    let mut scene = scene_of([
        Paint::Fill {
            rect: BOX,
            color: clear,
        },
        Paint::Fill {
            rect: outside,
            color: RED,
        },
        quad(Background::Solid(clear)),
        mask(1, Some(flat)),
        Paint::Image {
            tile: 12,
            rect: BOX,
            source: None,
            radii: [Fix::ZERO; 4],
            opacity: 0,
            gray: false,
        },
        Paint::Fill {
            rect: BOX,
            color: RED,
        },
    ])?;
    // The mark of a group stays with what is left of it.
    if let Some(op) = scene.ops.get_mut(3) {
        op.group = true;
    }
    scene.ops.push(Op {
        clip: Area::default(),
        ..on_window(mask(1, None))
    });
    let (omitted, frame) = shown(&scene)?;
    assert_eq!(omitted, 0);
    let expected = Op {
        group: true,
        ..on_window(Paint::Fill {
            rect: BOX,
            color: RED,
        })
    };
    assert_eq!(frame.scene.ops, [expected]);
    assert!(frame.scene.tiles.is_empty());
    Ok(())
}

#[test]
fn a_broken_operation_costs_only_itself() -> Outcome {
    let good = Paint::Fill {
        rect: BOX,
        color: RED,
    };
    let far = Rect { y: i32::MAX, ..BOX };
    let angle = Background::Linear {
        oklab: false,
        angle: f32::NAN,
        stops: [
            Stop {
                color: RED,
                at: 0.0,
            },
            Stop {
                color: RED,
                at: 1.0,
            },
        ],
    };
    let turned = Matrix {
        linear: [f32::NAN; 4],
        translation: [0.0; 2],
    };
    let broken = [
        mask(99, None),
        // A picture used as a mask.
        mask(12, None),
        mask(1, Some(turned)),
        quad(angle),
        Paint::Hole {
            rect: far,
            color: RED,
            id: 1,
        },
    ];
    let count = broken.len();
    let (omitted, frame) = shown(&scene_of(broken.into_iter().chain([good]))?)?;
    assert_eq!((omitted, frame.scene.ops.len()), (count, 1));
    // A fill that reaches outside every range is only cut.
    let endless = Paint::Fill {
        rect: Rect {
            x: i32::MIN,
            y: i32::MIN,
            w: u32::MAX,
            h: u32::MAX,
        },
        color: RED,
    };
    let (omitted, frame) = shown(&scene_of([endless])?)?;
    let whole = Paint::Fill {
        rect: WINDOW.rect(),
        color: RED,
    };
    assert_eq!(omitted, 0);
    assert_eq!(frame.scene.ops, [on_window(whole)]);
    Ok(())
}

#[test]
fn shadows_above_the_limit_are_left_out() -> Outcome {
    let shadow = Paint::Shadow {
        shape: WINDOW.rect(),
        radii: [Fix::ZERO; 4],
        sigma: Fix::from_px(4000.0),
        color: RED,
        inset: None,
    };
    let count = MAX_SHADOW_WINDOWS as usize;
    let (omitted, frame) = shown(&scene_of(vec![shadow; count + 5])?)?;
    assert_eq!((omitted, frame.scene.ops.len()), (5, count));
    Ok(())
}

/// Of more than a client bears the front stays, and the client takes the frame.
#[test]
fn what_is_too_much_is_left_out_at_the_back() -> Outcome {
    let shade = |at: usize| Rgba::new(at as u8, (at >> 8) as u8, 7, 128);
    let front = |paint: fn(Rgba) -> Paint, most: usize| -> Outcome {
        let ops = (0..most + 3).map(|at| paint(shade(at)));
        let mut scene = scene_of(ops)?;
        let line = |at: usize| Segment::Line {
            to: [at as f32 % 50.0, at as f32 % 30.0],
        };
        let contour = Contour {
            start: [0.0; 2],
            segments: (0..MAX_PATH_SEGMENTS).map(line).collect(),
        };
        let path = PathShape::new(false, [0.0, 0.0, 50.0, 30.0], vec![contour])?;
        scene.paths.insert(99, Arc::new(path));
        let (omitted, frame) = shown(&scene)?;
        assert_eq!((omitted, frame.scene.ops.len()), (3, most));
        let color = |op: Option<&Op>| match op.map(|op| op.paint) {
            Some(Paint::Fill { color, .. } | Paint::Mask { color, .. }) => Some(color),
            Some(Paint::Path {
                background: Background::Solid(color),
                ..
            }) => Some(color),
            _ => None,
        };
        assert_eq!(color(frame.scene.ops.first()), Some(shade(3)));
        assert_eq!(color(frame.scene.ops.last()), Some(shade(most + 2)));
        Ok(())
    };
    let fill = |color| Paint::Fill {
        rect: WINDOW.rect(),
        color,
    };
    front(fill, MAX_PAINTED_WINDOWS as usize)?;
    let tinted = |color| Paint::Mask {
        tile: 1,
        rect: Rect { w: 1, h: 1, ..BOX },
        color,
        matrix: None,
    };
    front(tinted, MAX_TINTED_MASKS as usize)?;
    let path = |color| Paint::Path {
        path: 99,
        x: 0,
        y: 0,
        background: Background::Solid(color),
    };
    front(path, MAX_PAINTED_SEGMENTS as usize / MAX_PATH_SEGMENTS)
}

#[test]
fn a_scene_above_the_counts_is_refused() -> Outcome {
    let dot = |at: usize| Paint::Fill {
        rect: Rect {
            x: (at % 100) as i32,
            y: 1,
            w: 1,
            h: 1,
        },
        color: RED,
    };
    let mut scene = empty(WINDOW.w, WINDOW.h);
    scene.ops = (0..MAX_OPERATIONS).map(|at| on_window(dot(at))).collect();
    assert_eq!(shown(&scene)?.1.scene.ops.len(), MAX_OPERATIONS);
    scene.ops.push(on_window(dot(0)));
    let refused = Pair::for_scene(&scene)?
        .encoder
        .encode(&scene, &Notes::default());
    let operations =
        |error: &Error| matches!(error, Error::Limit { what, .. } if *what == "operations");
    assert!(refused.is_err_and(|error| operations(&error)));

    // As many different clips, each of which cuts its picture.
    let mut scene = scene_of([])?;
    scene.ops = (0..=MAX_MASKS)
        .map(|at| Op {
            clip: Area {
                x: (at % 90) as u16,
                y: (at / 90) as u16,
                w: 5,
                h: 5,
            },
            group: false,
            paint: Paint::Image {
                tile: 12,
                rect: WINDOW.rect(),
                source: None,
                radii: [Fix::ZERO; 4],
                opacity: 255,
                gray: false,
            },
        })
        .collect();
    let refused = Pair::for_scene(&scene)?
        .encoder
        .encode(&scene, &Notes::default());
    let masks = |error: &Error| matches!(error, Error::Limit { what, .. } if *what == "masks");
    assert!(refused.is_err_and(|error| masks(&error)));
    scene.ops.pop();
    assert_eq!(shown(&scene)?.1.scene.ops.len(), MAX_MASKS);
    Ok(())
}

#[test]
fn notes_are_shortened_to_what_the_client_takes() -> Outcome {
    let scene = scene_of([mask(1, None)])?;
    let line = |text: String| TextLine { area: WINDOW, text };
    let mut notes = Notes {
        regions: (0..MAX_REGIONS + 10)
            .map(|at| Region {
                area: WINDOW,
                kinds: Kinds(at as u16),
            })
            .collect(),
        // Three bytes a character: the limit falls inside one.
        lines: vec![line("行".repeat(MAX_LINE_BYTES)), line("last".to_owned())],
        caret: None,
        accepts_text: true,
    };
    let (_, frame) = Pair::for_scene(&scene)?
        .show(&scene, &notes)?
        .ok_or("frame")?;
    // The last regions are on top.
    assert_eq!(frame.notes.regions.len(), MAX_REGIONS);
    assert_eq!(
        frame.notes.regions.first().map(|region| region.kinds.0),
        Some(10)
    );
    let lengths: Vec<_> = frame
        .notes
        .lines
        .iter()
        .map(|line| line.text.len())
        .collect();
    assert_eq!(lengths, [MAX_LINE_BYTES / 3 * 3, 4]);

    notes.lines = vec![line("x".repeat(MAX_LINE_BYTES)); 400];
    notes.lines.push(line("last".to_owned()));
    let (_, frame) = Pair::for_scene(&scene)?
        .show(&scene, &notes)?
        .ok_or("frame")?;
    let bytes: usize = frame
        .notes
        .lines
        .iter()
        .map(|line| line.text.len() + 10)
        .sum();
    assert!(bytes < MAX_NOTES_MESSAGE && bytes > MAX_NOTES_MESSAGE - 100_000);
    assert_eq!(
        frame.notes.lines.last().map(|line| line.text.as_str()),
        Some("last")
    );

    notes.lines = vec![line(String::new()); MAX_LINES + 1];
    let (_, frame) = Pair::for_scene(&scene)?
        .show(&scene, &notes)?
        .ok_or("frame")?;
    assert_eq!(frame.notes.lines.len(), MAX_LINES);

    // Areas are cut to the window; a caret without width keeps its place.
    let outside = Area { x: 101, ..WINDOW };
    let half = Area { x: 50, ..WINDOW };
    notes.regions = [outside, half]
        .map(|area| Region {
            area,
            kinds: Kinds::CLICK,
        })
        .to_vec();
    notes.caret = Some(Area {
        x: 100,
        y: 70,
        w: 0,
        h: 20,
    });
    let (_, frame) = Pair::for_scene(&scene)?
        .show(&scene, &notes)?
        .ok_or("frame")?;
    let areas: Vec<_> = frame
        .notes
        .regions
        .iter()
        .map(|region| region.area)
        .collect();
    assert_eq!(areas, [Area { w: 50, ..half }]);
    let caret = frame.notes.caret.ok_or("caret")?;
    assert_eq!((caret.x, caret.y, caret.w, caret.h), (100, 70, 0, 10));
    Ok(())
}

#[test]
fn large_pictures_shrink_to_a_tile() -> Outcome {
    // Left half opaque red, right half clear green: no green may bleed.
    let (width, height) = (3000_u32, 2000_u32);
    let row: Vec<u8> = (0..width)
        .flat_map(|x| {
            if x < 1500 {
                [0, 0, 200, 255]
            } else {
                [0, 200, 0, 0]
            }
        })
        .collect();
    let bytes = row.repeat(height as usize);
    let (tile, by) = Tile::shrunk(TileFormat::Bgra, width, height, &bytes)?;
    assert_eq!((tile.width(), tile.height(), by), (1500, 1000, 2));
    assert_eq!(tile.bytes().get(..4), Some([0, 0, 200, 255].as_slice()));
    assert_eq!(
        tile.bytes().get(1499 * 4..1500 * 4),
        Some([0; 4].as_slice())
    );
    // One column on the seam: half as opaque, but as red as before.
    let seam = [0, 0, 200, 255, 0, 200, 0, 0];
    let wide = [seam.as_slice(), &[0; 4 * 4097 - 8]].concat().repeat(2);
    let (tile, by) = Tile::shrunk(TileFormat::Bgra, 4097, 2, &wide)?;
    assert_eq!((tile.width(), tile.height(), by), (2049, 1, 2));
    assert_eq!(tile.bytes().get(..4), Some([0, 0, 200, 128].as_slice()));

    let small = vec![7; 12];
    let (tile, by) = Tile::shrunk(TileFormat::Coverage, 4, 3, &small)?;
    assert_eq!((tile.bytes(), by), (small.as_slice(), 1));
    // Smaller than it has to be, never smaller than one pixel.
    let (tile, by) = Tile::divided(TileFormat::Coverage, 4, 3, &small, 2)?;
    assert_eq!((tile.width(), tile.height(), by), (2, 2, 2));
    let (tile, by) = Tile::divided(TileFormat::Coverage, 4, 3, &small, u32::MAX)?;
    assert_eq!((tile.bytes(), by), ([7].as_slice(), 4));
    let side = 2048;
    assert_eq!(side * side, MAX_TILE_PIXELS);
    let most = vec![9; MAX_TILE_PIXELS];
    let (_, by) = Tile::shrunk(TileFormat::Coverage, side as u32, side as u32, &most)?;
    assert_eq!(by, 1);
    for (width, height, bytes) in [(0, 0, 0), (4, 3, 11), (u32::MAX, u32::MAX, 12)] {
        let bytes = vec![0; bytes];
        assert!(Tile::shrunk(TileFormat::Coverage, width, height, &bytes).is_err());
    }
    Ok(())
}

#[test]
fn a_matrix_keeps_its_meaning_when_its_operation_moves() {
    let linear = [0.0, -1.0, 1.0, 0.0];
    let origin = [300, 200];
    // A quarter turn about the middle of a 20 by 20 icon at the origin.
    let window = [320.0 + 200.0, 200.0 - 300.0];
    let matrix = Matrix::from_window(linear, window, origin);
    assert_eq!(matrix.translation, [20.0, 0.0]);
    assert_eq!(matrix.window_translation(origin), window);
    assert_eq!(matrix.window_translation([0, 0]), [20.0, 0.0]);
}

#[test]
fn the_debug_form_reads_like_the_prototype() -> Outcome {
    let mut random = Random(61);
    for _ in 0..20 {
        let mut scene = generate::scene(&mut random, 160, 120, 60)?;
        // Outlines have no counterpart in the prototype, holes neither.
        scene
            .ops
            .retain(|op| !matches!(op.paint, Paint::Path { .. } | Paint::Hole { .. }));
        for op in &mut scene.ops {
            match &mut op.paint {
                Paint::Image { source, .. } => *source = None,
                Paint::Quad { background, .. } => *background = Background::Solid(RED),
                Paint::Mask { matrix, .. } => *matrix = None,
                _ => {}
            }
        }
        let notes = Notes {
            caret: None,
            accepts_text: true,
            ..generate::notes(&mut random, Area::window(160, 120))
        };
        let shown = Pair::for_scene(&scene)?.show(&scene, &notes)?;
        let (_, frame) = shown.ok_or("frame")?;
        let json = frame.to_json(|_| true);
        let mut recording = Recording::default();
        recording.tiles(&json["tiles"])?;
        let ops = json["ops"].as_array().ok_or("ops")?;
        let (again, notes_again) = recording.scene(&json, ops, &json["notes"])?;
        assert_eq!(again.ops.len(), frame.scene.ops.len());
        for (again, op) in again.ops.iter().zip(&frame.scene.ops) {
            // A fill is a plain quad there.
            let paint = match (again.paint, op.paint) {
                (
                    Paint::Quad {
                        rect,
                        background: Background::Solid(color),
                        ..
                    },
                    Paint::Fill { .. },
                ) => Paint::Fill { rect, color },
                (paint, _) => paint,
            };
            assert_eq!((again.clip, paint), (op.clip, op.paint));
        }
        assert_eq!(again.tiles, frame.scene.tiles);
        assert_eq!(notes_again, *frame.notes);
    }
    // A tool that has the tiles asks for none.
    let scene = scene_of([mask(1, None)])?;
    let (_, frame) = shown(&scene)?;
    assert_eq!(frame.to_json(|_| false)["tiles"], Value::Array(Vec::new()));
    assert!(Arc::strong_count(&frame.scene) >= 1);
    Ok(())
}

#[test]
fn the_debug_form_has_outlines_and_holes() -> Outcome {
    let scene = scene_of([
        Paint::Path {
            path: 1,
            x: 3,
            y: 4,
            background: Background::Solid(RED),
        },
        Paint::Hole {
            rect: BOX,
            color: RED,
            id: 7,
        },
    ])?;
    let (_, frame) = shown(&scene)?;
    let json = frame.to_json(|_| true);
    assert_eq!(json["ops"][0][0], "v");
    assert_eq!(json["ops"][0][8], serde_json::json!([3.0, 4.0, 40.0, 30.0]));
    assert_eq!(
        json["ops"][1],
        serde_json::json!(["h", 10, 10, 20, 14, [0, 0, 100, 80], "#ff0000ff", 7])
    );
    let contours = scene.paths.get(&1).ok_or("path")?.contours().len();
    assert_eq!(json["paths"][0][2].as_array().map(Vec::len), Some(contours));
    Ok(())
}
