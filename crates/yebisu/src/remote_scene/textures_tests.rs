use super::*;
use yebisu_scene_wire::{Background, Contour, Fix, Op, Segment};

/// Of the surface; textures do not go by it.
const AREA: u64 = 100 * 100;

/// A spinner turns a mask a little further for every picture.
#[test]
fn a_spinner_does_not_fill_the_store() -> Result<(), yebisu_scene_wire::Error> {
    let tile = Tile::new(TileFormat::Coverage, 16, 16, vec![200; 256])?;
    let mut store = Store::with_budget(1024 * 1024);
    let color = Rgba::new(1, 2, 3, 255);
    let kept = store.mask(1, 7, &tile, color).map(|image| image.id);
    let rect = Rect {
        x: 0,
        y: 0,
        w: 16,
        h: 16,
    };
    let clip = Area::window(100, 100);
    for step in 0..2_000 {
        store.next_picture(vec![1], AREA);
        let (sin, cos) = (step as f32 / 50.0).sin_cos();
        let matrix = Matrix {
            linear: [cos, -sin, sin, cos],
            translation: [8.0 - 8.0 * cos + 8.0 * sin, 8.0 - 8.0 * sin - 8.0 * cos],
        };
        let turn = Turn {
            rect,
            matrix,
            clip,
            color,
        };
        let posed = store.turned(1, 7, &tile, turn);
        assert!(posed.is_some(), "picture {step}");
        drop(store.turned.take_evicted());
    }
    assert!(store.bytes() <= 1024 * 1024 && store.len() < 64);
    let again = store.mask(1, 7, &tile, color).map(|image| image.id);
    assert_eq!(kept, again, "the masks that stand still are not touched");
    Ok(())
}

const INK: Rgba = Rgba::new(1, 2, 3, 255);

/// A picture that turns one mask so often, each time to about this many pixels.
fn turning(sizes: &[[u32; 2]]) -> Result<Scene, yebisu_scene_wire::Error> {
    let clip = Area::window(8192, 8192);
    let mut scene = Scene {
        scale: 2.0,
        ..Scene::default()
    };
    let tile = Tile::new(TileFormat::Coverage, 1, 1, vec![255])?;
    scene.tiles.insert(7, Arc::new(tile));
    for [w, h] in sizes {
        scene.ops.push(Op {
            clip,
            group: false,
            paint: Paint::Mask {
                tile: 7,
                rect: Rect {
                    x: 0,
                    y: 0,
                    w: *w,
                    h: *h,
                },
                color: INK,
                matrix: Some(Matrix {
                    linear: [1.0, 0.1, 0.0, 1.0],
                    translation: [0.0, 0.0],
                }),
            },
        });
    }
    Ok(scene)
}

/// Paints the turned masks of `scene`; how many were there.
fn paint(store: &mut Store, scene: &Scene) -> usize {
    store.next_picture(vec![1], AREA);
    let turns = scene.ops.iter().filter_map(|op| match op.paint {
        Paint::Mask {
            tile,
            rect,
            color,
            matrix: Some(matrix),
        } => {
            let clip = op.clip;
            let turn = Turn {
                rect,
                matrix,
                clip,
                color,
            };
            Some((tile, turn))
        }
        _ => None,
    });
    turns
        .filter(|(id, turn)| {
            let tile = scene.tiles.get(id);
            tile.is_some_and(|tile| store.turned(1, *id, tile, *turn).is_some())
        })
        .count()
}

static GO: AtomicBool = AtomicBool::new(false);

/// Small ones are turned while painting, as a spinner needs. Above two
/// milliseconds of them a worker does it.
#[test]
fn a_worker_turns_what_is_large() -> Result<(), yebisu_scene_wire::Error> {
    let mut store = Store::default();
    let small = turning(&[[64, 64], [32, 32]])?;
    assert!(store.order([(&small, 1)]).is_empty());
    assert_eq!(paint(&mut store, &small), 2);
    let large = turning(&[[600, 600], [64, 65]])?;
    assert_eq!(paint(&mut store, &large), 1, "never on the UI thread");
    let order = store.order([(&large, 1)]);
    assert_eq!(order.turned.len(), 1, "the other one is there already");
    store.put(order.make(&GO));
    assert_eq!(paint(&mut store, &large), 2);
    assert!(store.order([(&large, 1)]).is_empty());
    Ok(())
}

/// A mod that turns a mask as large as the window costs itself, not the app.
#[test]
fn one_picture_turns_only_so_much() -> Result<(), yebisu_scene_wire::Error> {
    let sizes: Vec<_> = (1..=10).map(|step| [700 + step, 900]).collect();
    let scene = turning(&sizes)?;
    let mut store = Store::default();
    let order = store.order([(&scene, 1)]);
    assert!(order.turned_pixels <= TURNED_MOST);
    assert_eq!(order.turned.len(), 2);
    store.put(order.make(&GO));
    assert_eq!(paint(&mut store, &scene), 2);
    Ok(())
}

/// Lines from everywhere to everywhere: what takes longest to fill.
fn tangle(seed: u32, lines: usize) -> Result<Arc<PathShape>, yebisu_scene_wire::Error> {
    let mut state = u64::from(seed) + 1;
    let mut next = move || {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((state >> 40) % 2_000) as f32
    };
    let segments = (0..lines).map(|_| Segment::Line {
        to: [next(), next()],
    });
    let contour = Contour {
        start: [0.0, 0.0],
        segments: segments.collect(),
    };
    let bounds = [0.0, 0.0, 2_000.0, 2_000.0];
    Ok(Arc::new(PathShape::new(false, bounds, vec![contour])?))
}

/// Filling is never done while painting, ends after a while, and is not tried
/// again for what was given up.
#[test]
fn outlines_are_filled_by_a_worker_that_gives_up() -> Result<(), yebisu_scene_wire::Error> {
    let mut scene = Scene {
        scale: 2.0,
        ..Scene::default()
    };
    for path in 0..1_000 {
        scene.paths.insert(path, tangle(path, 200)?);
        scene.ops.push(Op {
            clip: Area::window(100, 100),
            group: false,
            paint: Paint::Path {
                path,
                x: 0,
                y: 0,
                background: Background::Solid(INK),
            },
        });
    }
    let mut store = Store::default();
    store.next_picture(vec![1], AREA);
    assert!(store.outline(1, 0).is_none());
    let order = store.order([(&scene, 1)]);
    assert_eq!(order.outlines.len(), 1_000);
    let start = Instant::now();
    let made = order.make(&GO);
    let took = start.elapsed();
    let built = made.outlines.iter().filter(|(_, path)| path.is_some());
    let built = built.count();
    println!("{built} of 1000 tangles in {took:?}");
    assert!(built > 0 && made.outlines.len() == 1_000);
    assert!(took < PATIENCE * 20, "{took:?}");
    store.put(made);
    store.next_picture(vec![1], AREA);
    assert!(store.outline(1, 0).is_some());
    assert!(store.outlines.bytes() <= OUTLINE_BYTES);
    if built < 1_000 {
        let again = store.order([(&scene, 1)]).outlines;
        assert!(again.len() < 1_000 - store.outlines.len() + 1);
    }
    Ok(())
}

/// The surface has closed, or the host: nothing goes on for nobody.
#[test]
fn a_worker_stops_when_nobody_wants_it() -> Result<(), yebisu_scene_wire::Error> {
    let scene = turning(&[[600, 600]])?;
    let order = Store::default().order([(&scene, 1)]);
    let made = order.make(&AtomicBool::new(true));
    assert!(made.images.is_empty() && made.outlines.is_empty());
    Ok(())
}

/// A wallpaper is unpacked by a worker too, for the same picture on the screen.
#[test]
fn large_tiles_are_left_to_a_worker() -> Result<(), yebisu_scene_wire::Error> {
    let tile = Tile::new(TileFormat::Bgra, 300, 300, vec![9; 300 * 300 * 4])?;
    let paint = Paint::Image {
        tile: 1,
        rect: Rect::default(),
        source: None,
        radii: [Fix::ZERO; 4],
        opacity: 128,
        gray: false,
    };
    let op = Op {
        clip: Area::window(10, 10),
        group: false,
        paint,
    };
    let mut scene = Scene {
        scale: 2.0,
        ops: vec![op, op],
        ..Scene::default()
    };
    scene.tiles.insert(1, Arc::new(tile.clone()));
    let mut store = Store::default();
    store.next_picture(vec![1], AREA);
    assert!(store.picture(1, 1, &tile, 128).is_none());
    let order = store.order([(&scene, 1)]);
    assert_eq!(order.flat.len(), 1);
    store.put(order.make(&GO));
    assert!(store.picture(1, 1, &tile, 128).is_some());
    assert!(store.picture(1, 1, &tile, 127).is_none(), "another look");
    assert_eq!(store.bytes(), cost(300 * 300));
    Ok(())
}

/// One pixel in ever new colours: a texture takes more than its pixels.
#[test]
fn the_number_of_textures_has_an_end() -> Result<(), yebisu_scene_wire::Error> {
    let tile = Tile::new(TileFormat::Coverage, 1, 1, vec![255])?;
    let mut store = Store::default();
    let mut made = 0_u32;
    for picture in 0..16_u32 {
        store.next_picture(vec![1], AREA);
        for at in 0..5_000_u32 {
            let [r, g, b, a] = (picture * 5_000 + at).to_le_bytes();
            let color = Rgba::new(r, g, b, a.max(1));
            made += u32::from(store.mask(1, 1, &tile, color).is_some());
        }
        drop(store.images.take_evicted());
    }
    assert_eq!(made, 16 * 4_096, "one picture makes only so many");
    assert!(store.len() < 49_152, "{}", store.len());
    assert!(store.bytes() <= TEXTURE_BYTES);
    Ok(())
}
