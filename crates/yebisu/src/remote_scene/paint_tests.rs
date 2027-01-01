//! Real frames of herdr-app, and made ones, painted by GPUI and straight from
//! the operations, must give the same pixels.
use super::{super::textures::cost, *};
use crate::remote_scene::tests::{
    easel::{Atlas, Easel, Sheet},
    support::{Outcome, record, recorded},
};
use gpui::{
    AnyWindowHandle, AppContext as _, HeadlessAppContext, IntoElement, NoopTextSystem,
    PlatformHeadlessRenderer, Render, Styled as _, canvas,
};
use image::RgbaImage;
use std::{
    collections::HashSet,
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};
use yebisu_scene_client::Fit;
use yebisu_scene_wire::{Contour, Matrix, PathShape, Segment, Tile, TileFormat, Viewport};

#[path = "paint_cost_tests.rs"]
mod cost_of_all;
#[path = "paint_real_tests.rs"]
mod real;

/// One picture on a window of its own.
struct Picture {
    scene: Arc<Scene>,
    epoch: u32,
    store: Store,
    omitted: usize,
    scale: f32,
    made: Duration,
    took: Duration,
    more: bool,
}

impl Render for Picture {
    fn render(&mut self, _: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let entity = cx.entity();
        canvas(
            |_, _, _| (),
            move |_, (), window, cx| {
                entity.update(cx, |this, _| {
                    let place = place(&this.scene, this.scale);
                    // What the surface lets a worker do before it shows one.
                    let start = Instant::now();
                    let order = this.store.order([(this.scene.as_ref(), this.epoch)]);
                    this.store.put(order.make(&AtomicBool::new(false)));
                    this.made = start.elapsed();
                    let start = Instant::now();
                    let area = u64::from(this.scene.width) * u64::from(this.scene.height);
                    this.store.next_picture(vec![this.epoch], area);
                    let store = &mut this.store;
                    this.omitted = paint(&this.scene, this.epoch, &place, store, window);
                    this.more = store.end_picture(window);
                    this.took = start.elapsed();
                });
            },
        )
        .size_full()
    }
}

/// The picture at the corner of the window, one pixel for each of its own.
fn place(scene: &Scene, scale: f32) -> Placement {
    let viewport = Viewport {
        width: scene.width,
        height: scene.height,
        scale,
    };
    let bounds = yebisu_scene_client::Bounds {
        x: 0.0,
        y: 0.0,
        width: f32::from(scene.width) / scale,
        height: f32::from(scene.height) / scale,
    };
    Placement::new(&Fit { bounds, viewport }, scene)
}

struct Studio {
    cx: HeadlessAppContext,
    window: AnyWindowHandle,
    picture: gpui::Entity<Picture>,
    atlas: Arc<Atlas>,
}

impl Studio {
    fn new(scene: Scene, store: Store) -> Outcome<Self> {
        let atlas = Arc::new(Atlas::default());
        let kept = atlas.clone();
        let size = seen(&scene);
        let renderer = move || {
            let atlas = kept.clone();
            let easel: Box<dyn PlatformHeadlessRenderer> = Box::new(Easel { atlas, size });
            Ok(Some(easel))
        };
        let text = Arc::new(NoopTextSystem);
        let mut cx = HeadlessAppContext::with_platform(text, Arc::new(()), renderer);
        let scale = scene.scale;
        let room = gpui::size(
            px(f32::from(scene.width) / scale),
            px(f32::from(scene.height) / scale),
        );
        let picture = cx.new(|_| Picture {
            scene: Arc::new(scene),
            epoch: 1,
            store,
            omitted: 0,
            scale,
            made: Duration::ZERO,
            took: Duration::ZERO,
            more: false,
        });
        let root = picture.clone();
        let window = cx
            .open_window(room, |_, _| root)
            .map_err(|error| error.to_string())?
            .into();
        Ok(Self {
            cx,
            window,
            picture,
            atlas,
        })
    }

    fn draw(&mut self) -> Outcome<RgbaImage> {
        let scale = self.cx.read_entity(&self.picture, |this, _| this.scale);
        let drawn = self.cx.update_window(self.window, |_, window, cx| {
            window.set_scale_factor(scale);
            window.refresh();
            window.draw(cx).clear(cx);
            window.render_to_image()
        });
        let drawn = drawn.map_err(|error| error.to_string())?;
        Ok(drawn.map_err(|error| error.to_string())?)
    }

    /// Paints without looking at what comes of it.
    fn time(&mut self) -> Outcome<(Duration, Duration)> {
        let scale = self.cx.read_entity(&self.picture, |this, _| this.scale);
        let drawn = self.cx.update_window(self.window, |_, window, cx| {
            window.set_scale_factor(scale);
            window.refresh();
            window.draw(cx).clear(cx);
        });
        drawn.map_err(|error| error.to_string())?;
        Ok(self
            .cx
            .read_entity(&self.picture, |this, _| (this.made, this.took)))
    }

    fn show(&mut self, scene: Scene) -> Outcome<RgbaImage> {
        self.cx.update_entity(&self.picture, |this, _| {
            this.scene = Arc::new(scene);
        });
        self.draw()
    }

    fn omitted(&self) -> usize {
        self.cx.read_entity(&self.picture, |this, _| this.omitted)
    }

    fn textures(&self) -> (usize, usize) {
        let read = |this: &Picture, _: &gpui::App| (this.store.len(), this.store.bytes());
        self.cx.read_entity(&self.picture, read)
    }
}

/// The part of a picture that is compared: all of a small one, and enough of a
/// whole window for bars, lists, text, icons and pictures.
fn seen(scene: &Scene) -> (u32, u32) {
    (scene.width.min(1300).into(), scene.height.min(900).into())
}

fn straight(scene: &Scene) -> RgbaImage {
    let (width, height) = seen(scene);
    let mut sheet = Sheet::new(width, height);
    for op in &scene.ops {
        sheet.operation(scene, op);
    }
    sheet.image()
}

/// The largest difference of a channel, and where.
fn differs(a: &RgbaImage, b: &RgbaImage) -> (u8, (u32, u32)) {
    assert_eq!(a.dimensions(), b.dimensions());
    let mut worst = (0, (0, 0));
    for ((x, y, a), b) in a.enumerate_pixels().zip(b.pixels()) {
        for (a, b) in a.0.iter().zip(b.0) {
            if a.abs_diff(b) > worst.0 {
                worst = (a.abs_diff(b), (x, y));
            }
        }
    }
    worst
}

const INK: Rgba = Rgba::new(200, 120, 40, 255);

fn scene(width: u16, height: u16, scale: f32, paints: Vec<(Area, bool, Paint)>) -> Scene {
    let ops = paints
        .into_iter()
        .map(|(clip, group, paint)| Op { clip, group, paint });
    Scene {
        window: 1,
        width,
        height,
        scale,
        ops: ops.collect(),
        ..Scene::default()
    }
}

fn rect(x: i32, y: i32, w: u32, h: u32) -> Rect {
    Rect { x, y, w, h }
}

/// The app itself, and more recordings named in `YEBISU_SCENE_RECORDINGS`, paths
/// with a colon between them (yebisu-scene-wire's scripts/pack-recording.py).
fn recordings() -> Outcome<Vec<(String, Vec<Scene>)>> {
    let scenes = |packed: &[u8]| -> Outcome<Vec<Scene>> {
        let frames = recorded::unpack(packed)?;
        Ok(frames.into_iter().map(|(scene, _)| scene).collect())
    };
    let mut all = vec![("app".to_owned(), scenes(recorded::APP)?)];
    if let Ok(more) = std::env::var("YEBISU_SCENE_RECORDINGS") {
        for path in more.split(':') {
            all.push((path.to_owned(), scenes(&std::fs::read(path)?)?));
        }
    }
    Ok(all)
}

#[test]
fn recorded_frames_are_painted_as_they_were_sent() -> Outcome {
    for (name, frames) in recordings()? {
        let first = frames.first().ok_or("no frames")?.clone();
        let mut studio = Studio::new(first, Store::default())?;
        for at in [0, frames.len() / 2, frames.len() - 1] {
            let scene = frames.get(at).ok_or("no such frame")?;
            let painted = studio.show(scene.clone())?;
            let (most, spot) = differs(&painted, &straight(scene));
            // GPUI keeps colours as hue, saturation and lightness.
            assert!(most <= 1, "{name}, {at}: off by {most} at {spot:?}");
            assert_eq!(studio.omitted(), 0);
            // What the Simulator's check compares its screenshots with.
            let (width, height) = seen(scene);
            let mut known = 0;
            for (x, y, color) in record::probes(scene, 37) {
                let (x, y) = (u32::from(x), u32::from(y));
                if x < width && y < height {
                    let [r, g, b, _] = painted.get_pixel(x, y).0;
                    let near = |a: u8, b: u8| a.abs_diff(b) <= 1;
                    let same = near(r, color.r) && near(g, color.g) && near(b, color.b);
                    assert!(same, "{name}, {at}: {x}, {y} is no {color:?}");
                    known += 1;
                }
            }
            assert!(known > 100, "{known} points with a known colour");
        }
    }
    Ok(())
}

/// What a session costs in textures. A mask needs one for every colour it is
/// painted in; this is how many that is in real frames.
#[test]
fn recorded_frames_need_few_textures() -> Outcome {
    for (name, frames) in recordings()? {
        let mut store = Store::default();
        let (mut most, mut tiles) = (0, HashSet::new());
        let mut slowest = Duration::ZERO;
        for scene in &frames {
            store.next_picture(vec![1], 0);
            let (start, mut here) = (Instant::now(), HashSet::new());
            for op in &scene.ops {
                if let Paint::Mask { tile, color, .. } = op.paint {
                    let pixels = scene.tiles.get(&tile).ok_or("no tile")?;
                    let _image = store.mask(1, tile, pixels, color).ok_or("no room")?;
                    here.insert((tile, color));
                    tiles.insert(tile);
                }
            }
            slowest = slowest.max(start.elapsed());
            most = most.max(here.len());
        }
        let (textures, bytes) = (store.len(), store.bytes());
        println!(
            "{name}: {} frames, {} masks, {textures} textures of {bytes} bytes for them, at \
             most {most} in one frame; at most {slowest:?} per frame to find or make them",
            frames.len(),
            tiles.len(),
        );
        assert!(
            textures < tiles.len() * 6,
            "a colour of its own for each use"
        );
        assert!(bytes < 16 * 1024 * 1024);
    }
    Ok(())
}

#[test]
fn places_and_clips_are_exact_at_every_scale() -> Outcome {
    let mut state = 7_u64;
    let mut next = move |end: u32| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((state >> 33) as u32) % end
    };
    for scale in [1.0, 1.25, 1.5, 2.0, 2.625, 3.0] {
        let mut paints = Vec::new();
        for at in 0..60 {
            let clip = Area {
                x: next(260) as u16,
                y: next(190) as u16,
                w: 1 + next(40) as u16,
                h: 1 + next(10) as u16,
            };
            let place = rect(
                next(300) as i32 - 20,
                next(200) as i32 - 20,
                1 + next(90),
                1 + next(60),
            );
            let color = Rgba::new(next(256) as u8, next(256) as u8, next(256) as u8, 255);
            let paint = match at % 5 {
                0 => Paint::Fill { rect: place, color },
                1 => Paint::Quad {
                    rect: place,
                    background: Background::Solid(color),
                    border: INK,
                    radii: [Fix::from_px(4.0); 4],
                    widths: [Fix::from_px(1.0); 4],
                    dashed: false,
                },
                2 => Paint::Line {
                    x: place.x,
                    y: place.y,
                    width: place.w,
                    thickness: 1 + next(3) as u16,
                    color,
                    wavy: false,
                },
                3 => Paint::Shadow {
                    shape: place,
                    radii: [Fix::ZERO; 4],
                    sigma: Fix::ZERO,
                    color,
                    inset: None,
                },
                _ => Paint::Mask {
                    tile: 1,
                    rect: rect(place.x, place.y, 7, 5),
                    color,
                    matrix: None,
                },
            };
            paints.push((clip, true, paint));
        }
        let mut scene = scene(300, 200, scale, paints);
        let mask: Vec<u8> = (0..35).map(|at| at * 7).collect();
        let tile = Tile::new(TileFormat::Coverage, 7, 5, mask)?;
        scene.tiles.insert(1, Arc::new(tile));
        let wanted = straight(&scene);
        let painted = Studio::new(scene, Store::default())?.draw()?;
        let (most, spot) = differs(&painted, &wanted);
        assert!(most <= 2, "at scale {scale}: {most} at {spot:?}");
    }
    Ok(())
}

/// GPUI draws shadows below fills and fills below pictures. The host's groups
/// stand against that.
#[test]
fn groups_keep_the_order_of_the_host() -> Outcome {
    let whole = Area::window(40, 40);
    let tile = Tile::new(TileFormat::Coverage, 20, 20, vec![255; 400])?;
    let mask = Paint::Mask {
        tile: 1,
        rect: rect(0, 0, 20, 20),
        color: Rgba::new(255, 0, 0, 255),
        matrix: None,
    };
    let fill = Paint::Fill {
        rect: rect(10, 0, 20, 20),
        color: Rgba::new(0, 255, 0, 255),
    };
    let shadow = Paint::Shadow {
        shape: rect(15, 0, 20, 20),
        radii: [Fix::ZERO; 4],
        sigma: Fix::ZERO,
        color: Rgba::new(0, 0, 255, 255),
        inset: None,
    };
    let paints = vec![
        (whole, true, mask),
        (whole, true, fill),
        (whole, true, shadow),
    ];
    let mut scene = scene(40, 40, 2.0, paints);
    scene.tiles.insert(1, Arc::new(tile));
    let wanted = straight(&scene);
    let painted = Studio::new(scene, Store::default())?.draw()?;
    assert!(differs(&painted, &wanted).0 <= 1);
    assert_eq!(
        painted.get_pixel(12, 5).0,
        [0, 255, 0, 255],
        "the fill is above"
    );
    Ok(())
}

#[test]
fn a_part_of_a_picture_is_the_part_that_was_meant() -> Outcome {
    let mut bytes = Vec::new();
    for at in 0..16_u8 {
        bytes.extend([at * 16, 255 - at * 16, at, 255]);
    }
    let tile = Tile::new(TileFormat::Bgra, 4, 4, bytes)?;
    let part = |x, y| {
        let source = Area { x, y, w: 2, h: 2 };
        Paint::Image {
            tile: 9,
            rect: rect(i32::from(x) * 20 + 3, i32::from(y) * 20 + 5, 2, 2),
            source: Some(source),
            radii: [Fix::ZERO; 4],
            opacity: 255,
            gray: false,
        }
    };
    let whole = Area::window(90, 90);
    let paints = vec![
        (whole, true, part(0, 0)),
        (whole, false, part(2, 1)),
        (whole, true, part(1, 2)),
    ];
    let mut scene = scene(90, 90, 2.0, paints);
    scene.tiles.insert(9, Arc::new(tile));
    let wanted = straight(&scene);
    let mut studio = Studio::new(scene, Store::default())?;
    assert_eq!(differs(&studio.draw()?, &wanted).0, 0);
    assert_eq!(
        studio.textures(),
        (1, cost(16)),
        "one texture for all parts"
    );
    Ok(())
}

fn turned(angle: f32) -> Matrix {
    // About the middle of a mask of 4 by 4 pixels.
    let (sin, cos) = angle.to_radians().sin_cos();
    Matrix {
        linear: [cos, -sin, sin, cos],
        translation: [2.0 - 2.0 * cos + 2.0 * sin, 2.0 - 2.0 * sin - 2.0 * cos],
    }
}

#[test]
fn a_turned_mask_is_sampled_as_a_sprite() -> Outcome {
    let mask: Vec<u8> = (0..16).map(|at| at * 16).collect();
    let tile = Arc::new(Tile::new(TileFormat::Coverage, 4, 4, mask.clone())?);
    let show = |matrix: Matrix, clip: Area| -> Outcome<RgbaImage> {
        let color = Rgba::new(255, 255, 255, 255);
        let paint = Paint::Mask {
            tile: 1,
            rect: rect(10, 20, 4, 4),
            color,
            matrix: Some(matrix),
        };
        let mut scene = scene(40, 40, 2.0, vec![(clip, true, paint)]);
        scene.tiles.insert(1, tile.clone());
        Studio::new(scene, Store::default())?.draw()
    };
    let whole = Area::window(40, 40);
    let at = |image: &RgbaImage, x: u32, y: u32| image.get_pixel(10 + x, 20 + y).0[0];
    let quarter = show(turned(90.0), whole)?;
    for y in 0..4_u32 {
        for x in 0..4_u32 {
            // A quarter turn to the right.
            let from = ((3 - x) * 4 + y) as usize;
            let wanted = mask.get(from).copied().unwrap_or_default();
            assert!(at(&quarter, x, y).abs_diff(wanted) <= 1, "at {x}, {y}");
        }
    }
    let half = show(turned(180.0), whole)?;
    assert!(at(&half, 0, 0).abs_diff(240) <= 1);
    // Its corners reach out of the box it had.
    let eighth = show(turned(45.0), whole)?;
    let lit = eighth.pixels().filter(|pixel| pixel.0[0] > 0).count();
    assert!((12..=20).contains(&lit), "{lit}");
    let clip = Area {
        x: 0,
        y: 0,
        w: 12,
        h: 40,
    };
    let cut = show(turned(90.0), clip)?;
    assert_eq!(at(&cut, 2, 1), 0);
    assert_eq!(at(&cut, 1, 1), at(&quarter, 1, 1));
    Ok(())
}

fn triangle(even_odd: bool) -> Outcome<PathShape> {
    let line = |to| Segment::Line { to };
    let contours = vec![Contour {
        start: [0.0, 0.0],
        segments: vec![line([30.0, 0.0]), line([0.0, 30.0])],
    }];
    Ok(PathShape::new(even_odd, [0.0, 0.0, 30.0, 30.0], contours)?)
}

#[test]
fn an_outline_goes_where_it_belongs() -> Outcome {
    let paint = |x, y| Paint::Path {
        path: 3,
        x,
        y,
        background: Background::Solid(INK),
    };
    let whole = Area::window(100, 60);
    let left = Area {
        x: 50,
        y: 10,
        w: 6,
        h: 40,
    };
    let paints = vec![(whole, true, paint(5, 6)), (left, true, paint(50, 10))];
    let mut scene = scene(100, 60, 2.0, paints);
    scene.paths.insert(3, Arc::new(triangle(false)?));
    let painted = Studio::new(scene, Store::default())?.draw()?;
    let lit = |x, y| painted.get_pixel(x, y).0[0] > 0;
    assert!(lit(6, 7) && lit(20, 12) && !lit(33, 34) && !lit(4, 7));
    assert!(lit(52, 20) && !lit(57, 20), "cut at its clip");
    Ok(())
}

#[test]
fn a_small_budget_leaves_out_what_does_not_fit_and_forgets_the_oldest() -> Outcome {
    let whole = Area::window(64, 64);
    let tile = Arc::new(Tile::new(TileFormat::Coverage, 8, 8, vec![255; 64])?);
    let frame = |from: u8, count: u8| {
        let paints = (from..from + count).map(|shade| {
            let paint = Paint::Mask {
                tile: 1,
                rect: rect(i32::from(shade % 8) * 8, i32::from(shade / 8 % 8) * 8, 8, 8),
                color: Rgba::new(shade, 0, 0, 255),
                matrix: None,
            };
            (whole, false, paint)
        });
        let mut scene = scene(64, 64, 2.0, paints.collect());
        scene.tiles.insert(1, tile.clone());
        scene
    };
    // Room for ten textures, and two turned ones.
    let store = Store::with_budget(cost(8 * 8) * 12);
    let mut studio = Studio::new(frame(1, 8), store)?;
    studio.draw()?;
    assert_eq!((studio.omitted(), studio.atlas.len()), (0, 8));
    for from in 2..30 {
        studio.show(frame(from * 8, 8))?;
        assert_eq!(studio.omitted(), 0, "older pictures make room");
        assert!(studio.atlas.len() <= 10, "the atlas lets go as well");
    }
    studio.show(frame(1, 14))?;
    assert_eq!(studio.omitted(), 4, "the rest of the picture is there");
    let window = studio.window;
    let picture = studio.picture.clone();
    let cleared = studio.cx.update_window(window, |_, window, cx| {
        picture.update(cx, |this, _| this.store.clear(window));
    });
    cleared.map_err(|error| error.to_string())?;
    assert_eq!((studio.atlas.len(), studio.textures()), (0, (0, 0)));
    Ok(())
}

#[test]
fn another_epoch_starts_with_other_textures() -> Outcome {
    let mask = Paint::Mask {
        tile: 1,
        rect: rect(0, 0, 2, 2),
        color: INK,
        matrix: None,
    };
    let picture = |coverage: u8| -> Outcome<Scene> {
        let mut scene = scene(8, 8, 2.0, vec![(Area::window(8, 8), true, mask)]);
        let tile = Tile::new(TileFormat::Coverage, 2, 2, vec![coverage; 4])?;
        scene.tiles.insert(1, Arc::new(tile));
        Ok(scene)
    };
    let mut studio = Studio::new(picture(255)?, Store::default())?;
    let before = studio.draw()?;
    studio
        .cx
        .update_entity(&studio.picture.clone(), |this, _| this.epoch = 2);
    let after = studio.show(picture(0)?)?;
    assert_ne!(before.get_pixel(0, 0), after.get_pixel(0, 0));
    assert_eq!(studio.atlas.len(), 1, "the old one is gone");
    Ok(())
}

/// Numbers at the end of what the wire allows must not stop the app.
#[test]
fn extremes_of_the_wire_are_painted_without_a_panic() -> Outcome {
    let whole = Area::window(20, 20);
    let far = 1 << 24;
    let slash = Background::Slash {
        color: INK,
        width: 4096.0,
        interval: 4096.0,
    };
    let checker = Background::Checker {
        color: INK,
        cell: 4096.0,
    };
    let quad = |background, rect| Paint::Quad {
        rect,
        background,
        border: INK,
        radii: [Fix(u16::MAX); 4],
        widths: [Fix(u16::MAX); 4],
        dashed: true,
    };
    let everywhere = Rect::from_edges(-far, -far, far, far);
    let shadow = |inset| Paint::Shadow {
        shape: everywhere,
        radii: [Fix(u16::MAX); 4],
        sigma: Fix::from_px(256.0),
        color: INK,
        inset,
    };
    let element = Inset {
        rect: rect(-far, 0, 0, 0),
        radii: [Fix(u16::MAX); 4],
    };
    let mask = Paint::Mask {
        tile: 1,
        rect: everywhere,
        color: INK,
        matrix: Some(Matrix {
            linear: [64.0, 0.0, 0.0, 64.0],
            translation: [-1_048_576.0, 1_048_576.0],
        }),
    };
    let paints = [
        quad(slash, everywhere),
        quad(checker, rect(0, 0, 0, 0)),
        shadow(None),
        shadow(Some(element)),
        mask,
        Paint::Line {
            x: -far,
            y: 0,
            width: 1 << 25,
            thickness: 256,
            color: INK,
            wavy: true,
        },
        Paint::Path {
            path: 1,
            x: far,
            y: -far,
            background: slash,
        },
    ];
    let paints = paints.map(|paint| (whole, true, paint)).to_vec();
    let mut scene = scene(20, 20, 2.0, paints);
    let tile = Tile::new(TileFormat::Coverage, 1, 1, vec![255])?;
    scene.tiles.insert(1, Arc::new(tile));
    scene.paths.insert(1, Arc::new(triangle(true)?));
    Studio::new(scene, Store::default())?.draw()?;
    Ok(())
}
