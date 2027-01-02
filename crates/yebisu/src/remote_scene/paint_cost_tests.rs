//! Pictures within every limit of one operation that are too much all together.
use super::*;
use yebisu_scene_wire::limits::{MAX_OPERATIONS, MAX_PAINTED_WINDOWS, MAX_PATH_SEGMENTS};

const WHOLE: Area = Area {
    x: 0,
    y: 0,
    w: 400,
    h: 300,
};

/// So many teeth side by side. No line crosses another.
fn comb(lines: usize) -> Outcome<Arc<PathShape>> {
    let mut segments: Vec<Segment> = (1..lines)
        .map(|at| Segment::Line {
            to: [at as f32 * 0.05, if at % 2 == 0 { 20.0 } else { 100.0 }],
        })
        .collect();
    let width = lines as f32 * 0.05;
    segments.push(Segment::Line { to: [width, 0.0] });
    let contour = Contour {
        start: [0.0, 0.0],
        segments,
    };
    let shape = PathShape::new(false, [0.0, 0.0, width, 100.0], vec![contour])?;
    Ok(Arc::new(shape))
}

fn outline(path: u32, at: usize) -> Paint {
    Paint::Path {
        path,
        x: (at % 200) as i32,
        y: 0,
        background: Background::Solid(INK),
    }
}

fn spent(studio: &Studio) -> (usize, usize) {
    let read = |this: &Picture, _: &gpui::App| (this.omitted, this.store.spend.painted_vertices());
    studio.cx.read_entity(&studio.picture, read)
}

/// 9.6 KB on the wire that took 3 GiB: GPUI copies an outline for every time it
/// is painted.
#[test]
fn an_outline_is_counted_as_often_as_it_is_painted() -> Outcome {
    let count = 4_000;
    let paints = (0..count).map(|at| (WHOLE, false, outline(1, at)));
    let mut scene = scene(400, 300, 2.0, paints.collect());
    scene.paths.insert(1, comb(MAX_PATH_SEGMENTS)?);
    let mut studio = Studio::new(scene, Store::default())?;
    let (_, took) = studio.time()?;
    let (omitted, vertices) = spent(&studio);
    println!("{omitted} of {count} left out, {vertices} vertices painted in {took:?}");
    assert!(omitted > 0 && omitted < count, "{omitted}");
    assert!(vertices <= 512 * 1024, "{vertices}");
    assert!(vertices > 400 * 1024, "as many as fit");
    Ok(())
}

/// More outlines than the store takes, and some that are left out: the picture is
/// painted once, not again and again.
#[test]
fn outlines_that_never_fit_ask_for_no_other_picture() -> Outcome {
    let paths = 12;
    let paints = (1..=paths).map(|path| (WHOLE, false, outline(path, 0)));
    let mut scene = scene(400, 300, 2.0, paints.collect());
    for path in 1..=paths {
        scene.paths.insert(path, comb(256)?);
    }
    // Room for some of them, each with 765 corners of 32 bytes.
    let mut studio = Studio::new(scene, Store::with_budget(128 << 10))?;
    for _ in 0..10 {
        studio.time()?;
        assert!(!studio.cx.read_entity(&studio.picture, |this, _| this.more));
    }
    let omitted = studio.omitted();
    assert!((1..12).contains(&omitted), "it is known: {omitted}");
    Ok(())
}

/// 116 KB on the wire that were 260 gigapixels on the screen of an iPad.
#[test]
fn no_picture_paints_a_pixel_without_end() -> Outcome {
    let windows = MAX_PAINTED_WINDOWS as usize;
    let small = Paint::Fill {
        rect: rect(10, 10, 20, 20),
        color: Rgba::new(0, 255, 0, 255),
    };
    let fill = Paint::Fill {
        rect: rect(0, 0, 400, 300),
        color: INK,
    };
    let paints = vec![(WHOLE, true, fill); MAX_OPERATIONS - 1];
    let mut scene = scene(400, 300, 2.0, paints);
    scene.ops.push(Op {
        clip: WHOLE,
        group: true,
        paint: small,
    });
    let mut studio = Studio::new(scene, Store::default())?;
    let (_, took) = studio.time()?;
    println!("{MAX_OPERATIONS} operations looked at in {took:?}");
    assert_eq!(studio.omitted(), MAX_OPERATIONS - windows);
    // The same with less, where what fits beside the large ones is there.
    let mut paints = vec![(WHOLE, true, fill); windows - 1];
    paints.extend([(WHOLE, true, small), (WHOLE, true, fill)]);
    let painted = studio.show(self::scene(400, 300, 2.0, paints))?;
    assert_eq!(studio.omitted(), 1);
    assert_eq!(painted.get_pixel(15, 15).0, [0, 255, 0, 255]);
    Ok(())
}

/// New masks by the thousand come over a few pictures, and then it is over.
#[test]
fn new_textures_are_spread_over_pictures_that_end() -> Outcome {
    let count = 10_000_u32;
    let paints = (0..count).map(|at| {
        let [r, g, b, _] = at.to_le_bytes();
        let paint = Paint::Mask {
            tile: 1,
            rect: rect((at % 400) as i32, (at / 400) as i32, 1, 1),
            color: Rgba::new(r, g, b, 255),
            matrix: None,
        };
        (WHOLE, false, paint)
    });
    let mut scene = scene(400, 300, 2.0, paints.collect());
    let tile = Tile::new(TileFormat::Coverage, 1, 1, vec![255])?;
    scene.tiles.insert(1, Arc::new(tile));
    let mut studio = Studio::new(scene, Store::default())?;
    let mut left = Vec::new();
    loop {
        studio.time()?;
        left.push(studio.omitted());
        if !studio.cx.read_entity(&studio.picture, |this, _| this.more) {
            break;
        }
    }
    // The window was painted for the first time when it opened.
    assert_eq!(left, [10_000 - 8_192, 0]);
    Ok(())
}
