//! Quads split as GPUI 0.3.14 splits them come out as one, and look the same.

mod support;

use support::{
    Outcome, Pair,
    generate::{Random, empty},
    raster::Picture,
};
use yebisu_scene_wire::{Area, Background, Fix, Notes, Op, Paint, Rect, Rgba};

const WINDOW: Area = Area {
    x: 0,
    y: 0,
    w: 200,
    h: 150,
};

struct Quad {
    rect: Rect,
    background: Rgba,
    border: Rgba,
    radii: [f32; 4],
    widths: [f32; 4],
}

impl Quad {
    fn op(&self, clip: Area, shaped: bool) -> Op {
        let fixes =
            |values: [f32; 4]| values.map(|value| Fix::from_px(if shaped { value } else { 0.0 }));
        Op {
            clip,
            group: false,
            paint: Paint::Quad {
                rect: self.rect,
                background: Background::Solid(self.background),
                border: self.border,
                radii: fixes(self.radii),
                widths: fixes(self.widths),
                dashed: false,
            },
        }
    }

    /// `Window::insert_quad` with `largest_border_interior`.
    fn split(&self, content: [f32; 4]) -> Vec<Op> {
        let (x, y) = (self.rect.x as f32, self.rect.y as f32);
        let (w, h) = (self.rect.w as f32, self.rect.h as f32);
        let diagonal = w.hypot(h);
        let (cos, sin) = (h / diagonal, w / diagonal);
        let [tl, tr, br, bl] = self.radii;
        let [top, right, bottom, left] = self.widths;
        let inset = |radius: f32, wx: f32, wy: f32| {
            (
                wx.max(radius - (radius - wx) * cos),
                wy.max(radius - (radius - wy) * sin),
            )
        };
        let (a, b) = (inset(tl, left, top), inset(tr, right, top));
        let (c, d) = (inset(br, right, bottom), inset(bl, left, bottom));
        let inner_left = x + a.0.max(d.0) + 1.0;
        let inner_top = y + a.1.max(b.1) + 1.0;
        let inner_right = x + w - b.0.max(c.0) - 1.0;
        let inner_bottom = y + h - d.1.max(c.1) - 1.0;
        let clip = |edges: [f32; 4]| {
            let [l, t, r, b] = edges;
            let [cl, ct, cr, cb] = content;
            Area::snapped([l.max(cl), t.max(ct), r.min(cr), b.min(cb)], WINDOW)
        };
        if inner_right <= inner_left || inner_bottom <= inner_top {
            return vec![self.op(clip([x, y, x + w, y + h]), true)];
        }
        let mut pieces = Vec::new();
        if self.background.a > 0 {
            let inner = clip([inner_left, inner_top, inner_right, inner_bottom]);
            pieces.push(self.op(inner, false));
        }
        for strip in [
            [x, y, x + w, inner_top],
            [x, inner_bottom, x + w, y + h],
            [x, inner_top, inner_left, inner_bottom],
            [inner_right, inner_top, x + w, inner_bottom],
        ] {
            pieces.push(self.op(clip(strip), true));
        }
        pieces
    }
}

#[test]
fn split_quads_come_together_and_look_the_same() -> Outcome {
    let mut random = Random(31);
    let (mut split, mut whole, mut quads) = (0, 0, 0);
    for round in 0..60 {
        let mut scene = empty(WINDOW.w, WINDOW.h);
        for _ in 0..8 {
            let rect = Rect {
                x: random.range(-10, 150),
                y: random.range(-10, 100),
                w: random.range(8, 120) as u32,
                h: random.range(8, 90) as u32,
            };
            let half = rect.w.min(rect.h) as f32 / 2.0;
            let radius = random.unit() * half;
            let width = random.range(0, 4) as f32;
            let radii = match random.below(4) {
                0 => [0.0; 4],
                1 => [half; 4],
                2 => [radius; 4],
                _ => std::array::from_fn(|_| random.unit() * half),
            };
            let widths = match random.below(3) {
                0 => [0.0; 4],
                1 => [width; 4],
                _ => std::array::from_fn(|_| random.range(0, 4) as f32),
            };
            let hollow = random.chance(3) && widths != [0.0; 4];
            let quad = Quad {
                rect,
                background: if hollow {
                    Rgba::default()
                } else {
                    random.color()
                },
                border: random.color(),
                radii,
                widths,
            };
            if radii == [0.0; 4] && widths == [0.0; 4] {
                continue;
            }
            // Half of them under a scroll container that cuts at fractions.
            let content = if random.chance(2) {
                [0.0, 0.0, 200.0, 150.0]
            } else {
                [20.4, 15.6, 150.5, 111.3]
            };
            let mut pieces = quad.split(content);
            if let Some(first) = pieces.first_mut() {
                first.group = true;
            }
            quads += usize::from(pieces.iter().any(|piece| !piece.clip.is_empty()));
            scene.ops.extend(pieces);
        }
        split += scene.ops.len();
        let Some((_, frame)) = Pair::for_scene(&scene)?.show(&scene, &Notes::default())? else {
            continue;
        };
        whole += frame.scene.ops.len();
        let difference = Picture::of(&scene).difference(&Picture::of(&frame.scene));
        assert!(difference <= 1.0, "round {round}: changed by {difference}");
    }
    println!("{quads} quads, {split} pieces, {whole} operations sent");
    // Nearly every quad is one operation again.
    assert!(
        whole * 10 <= quads * 12,
        "{whole} operations for {quads} quads"
    );
    Ok(())
}

#[test]
fn quads_that_only_look_like_pieces_stay_apart() -> Outcome {
    let quad = Quad {
        rect: Rect {
            x: 10,
            y: 10,
            w: 60,
            h: 40,
        },
        background: Rgba::new(255, 0, 0, 128),
        border: Rgba::new(0, 0, 255, 255),
        radii: [8.0; 4],
        widths: [2.0; 4],
    };
    let area = |x, y, w, h| Area { x, y, w, h };
    let cases = [
        // The same quad twice.
        vec![quad.op(WINDOW, true), quad.op(WINDOW, true)],
        // A plain interior that reaches into the corners.
        vec![
            quad.op(area(10, 10, 60, 20), false),
            quad.op(area(10, 30, 60, 20), true),
        ],
        // A translucent background with a hole in the middle.
        vec![
            quad.op(area(10, 10, 60, 12), true),
            quad.op(area(10, 38, 60, 12), true),
        ],
    ];
    for ops in cases {
        let mut scene = empty(WINDOW.w, WINDOW.h);
        scene.ops = ops;
        let shown = Pair::for_scene(&scene)?.show(&scene, &Notes::default())?;
        let (_, frame) = shown.ok_or("frame")?;
        assert_eq!(frame.scene.ops.len(), 2);
        let difference = Picture::of(&scene).difference(&Picture::of(&frame.scene));
        assert!(difference <= 1.0);
    }
    Ok(())
}
