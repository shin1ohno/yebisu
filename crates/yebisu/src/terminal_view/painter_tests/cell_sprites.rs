//! What the cell-sized shapes cover, pixel by pixel: the documents the
//! painter hands to GPUI, rasterized by GPUI's own renderer at the size and
//! with the averaging `paint_svg` uses.
use super::{
    graphics::Graphic,
    sprite::{Cell, Sprite, svg},
    *,
};

/// Alpha of each device pixel, 0 to 1, by row.
type Mask = Vec<Vec<f32>>;

fn mask(sprite: Sprite, cell: Cell, cx: &mut TestAppContext) -> Mask {
    let renderer = cx.update(|cx| cx.svg_renderer());
    let Ok(svg) = renderer.parse_svg(svg(sprite, cell).as_bytes()) else {
        panic!("{sprite:?} is not an SVG document");
    };
    let side = |pixels: u32| DevicePixels((pixels * 2) as i32);
    let doubled = size(side(cell.width), side(cell.height));
    let Ok(image) = renderer.render_parsed(&svg, SvgSize::ExactSize(doubled)) else {
        panic!("{sprite:?} does not rasterize");
    };
    let Some(bytes) = image.as_bytes(0) else {
        panic!("{sprite:?} has no pixels");
    };
    let alpha =
        |x: usize, y: usize| f32::from(bytes[(y * cell.width as usize * 2 + x) * 4 + 3]) / 255.;
    (0..cell.height as usize)
        .map(|y| {
            (0..cell.width as usize)
                .map(|x| {
                    let (x, y) = (x * 2, y * 2);
                    (alpha(x, y) + alpha(x + 1, y) + alpha(x, y + 1) + alpha(x + 1, y + 1)) / 4.
                })
                .collect()
        })
        .collect()
}

fn at(cell: Bounds<Pixels>, scale: f32) -> Cell {
    let snap = |value: Pixels| px((f32::from(value) * scale).round() / scale);
    let near = point(snap(cell.left()), snap(cell.top()));
    let far = point(snap(cell.right()), snap(cell.bottom()));
    let Some(cell) = Cell::new(cell, near, far, scale) else {
        panic!("{cell:?} is an ordinary cell");
    };
    cell
}

fn sprite(code: u32) -> Sprite {
    let Some(sprite) = char::from_u32(code).and_then(|ch| Sprite::from_symbol(&ch.to_string()))
    else {
        panic!("U+{code:X} is not drawn");
    };
    sprite
}

/// Paints one row of 10 x 20 cells and returns the painter that did.
fn paint(symbols: Vec<String>, cx: &mut TestAppContext) -> TerminalPainter {
    let (_, cx) = cx.add_window_view(|_, _| Empty);
    let frame = FrameData {
        width: symbols.len() as u16,
        height: 1,
        cells: symbols.iter().map(|symbol| cell(symbol)).collect(),
        cursor: None,
        hyperlinks: vec![],
        graphics: vec![],
    };
    let painter = std::rc::Rc::new(std::cell::RefCell::new(TerminalPainter::default()));
    let painted = painter.clone();
    cx.draw(Point::default(), size(px(800.), px(100.)), |_, _| {
        canvas(
            |_, _, _| (),
            move |_, _, window, cx| {
                let mut painter = painted.borrow_mut();
                painter.set_appearance(14., 20., Theme::default());
                painter.paint_frame(
                    &frame,
                    Point::default(),
                    None,
                    Ground::Opaque,
                    10.,
                    &font("Menlo"),
                    &[],
                    &[],
                    None,
                    None,
                    window,
                    cx,
                );
            },
        )
        .size_full()
    });
    painter.take()
}

/// herdr-app #957: Fira Code 11 at 2x, a cell of 14 x 27 device pixels.
#[gpui::test]
fn issue_957_prompt_arrows_keep_smooth_edges_and_their_tips(cx: &mut TestAppContext) {
    let cell = at(Bounds::new(Point::default(), size(px(7.), px(13.5))), 2.);
    assert_eq!((cell.width, cell.height), (14, 27));
    let arrow = mask(sprite(0xe0b0), cell, cx);
    // The triangle's width halfway down each half row.
    let exact = |row: usize| {
        let width = |y: f32| 14. * (1. - (2. * y / 27. - 1.).abs());
        let y = row as f32;
        (width(y + 0.25) + width(y + 0.75)) / 2.
    };
    for (row, pixels) in arrow.iter().enumerate() {
        let covered: f32 = pixels.iter().sum();
        assert!(
            (covered - exact(row)).abs() < 0.1,
            "row {row} covers {covered} pixels, not {}",
            exact(row)
        );
        assert!(covered > 0., "row {row} is lost");
        assert_eq!(pixels[13] > 0.5, row == 13, "the tip in row {row}");
    }
    let left = mask(sprite(0xe0b2), cell, cx);
    for (row, (pixels, mirrored)) in arrow.iter().zip(&left).enumerate() {
        for (a, b) in pixels.iter().zip(mirrored.iter().rev()) {
            assert!((a - b).abs() < 0.02, "row {row}: {a} and {b}");
        }
    }
    // The round caps fill three quarters and more, and reach every edge.
    for code in [0xe0b4, 0xe0b6] {
        let cap = mask(sprite(code), cell, cx);
        let covered: f32 = cap.iter().flatten().sum();
        let ellipse = std::f32::consts::FRAC_PI_4 * 14. * 27.;
        assert!((covered - ellipse).abs() < 2., "U+{code:X}: {covered}");
        assert!(cap[0].iter().sum::<f32>() > 0. && cap[26].iter().sum::<f32>() > 0.);
    }
    // And this is what a prompt gets, not a path sampled four times.
    let prompt = ["\u{e0b0}", "\u{e0b2}", "\u{e0b4}", "\u{e0b6}"].map(str::to_owned);
    let painter = paint(prompt.to_vec(), cx);
    assert_eq!(painter.painted_separators.len(), 4);
    assert_eq!((painter.sprites.len(), painter.sprites.coarse), (4, 0));
}

/// The edges a branch character joins: up, right, down, left.
fn joined(code: u32) -> [bool; 4] {
    const EDGES: [&str; 60] = [
        // Fades end at the edge they fade toward.
        "l", "r", "u", "d", "dr", "dl", "ur", "ul", "udr", "udr", "udr", "udl", "udl", "udl", "dlr",
        "dlr", "dlr", "ulr", "ulr", "ulr", "udlr", "udlr", "udlr", "udlr", "udlr", "udlr", "udlr",
        "udlr", "", "", "r", "r", "l", "l", "lr", "lr", "d", "d", "u", "u", "ud", "ud", "dr", "dr",
        "dl", "dl", "ur", "ur", "ul", "ul", "udr", "udr", "udl", "udl", "dlr", "dlr", "ulr", "ulr",
        "udlr", "udlr",
    ];
    let edges = EDGES[(code - 0xf5d2) as usize];
    ['u', 'r', 'd', 'l'].map(|edge| edges.contains(edge))
}

#[gpui::test]
fn issue_1700_branch_characters_join_the_lines_of_the_next_cells(cx: &mut TestAppContext) {
    for scale in [1., 1.25, 2., 3.] {
        // Fractional cells put the line on other pixels from column to column.
        for column in 0..3 {
            let (width, height) = (8.53, 20.7);
            let bounds = Bounds::new(
                point(px(3.27 + column as f32 * width), px(7.13)),
                size(px(width), px(height)),
            );
            let cell = at(bounds, scale);
            let (stroke, x, y) = (
                cell.stroke as usize,
                cell.column as usize,
                cell.row as usize,
            );
            // The same pixels as `│` and `─` in this very cell.
            for (line, across) in [("│", false), ("─", true)] {
                let mut rects = Vec::new();
                if let Some(graphic) = Graphic::from_symbol(line) {
                    graphic.rectangles(bounds, scale, |rect| rects.push(rect));
                }
                let device = |value: Pixels| (f32::from(value) * scale).round() as i32;
                let (from, start) = if across {
                    (device(rects[0].top()), device(bounds.top()) + y as i32)
                } else {
                    (device(rects[0].left()), device(bounds.left()) + x as i32)
                };
                assert_eq!(from, start, "{line} at scale {scale}, column {column}");
            }
            for code in 0xf5d2..=0xf60d {
                let pixels = mask(sprite(code), cell, cx);
                let ink: f32 = pixels.iter().flatten().sum();
                assert!(ink > 1., "U+{code:X} is empty at scale {scale}");
                let (right, bottom) = (cell.width as usize - 1, cell.height as usize - 1);
                let edge = |on_edge: &dyn Fn(usize) -> f32, length: usize, band: usize| {
                    // All of the line's pixels, and none beside it.
                    let line = (band..band + stroke).map(on_edge).fold(1., f32::min);
                    let beside = (0..length)
                        .filter(|i| !(band..band + stroke).contains(i))
                        .map(on_edge)
                        .fold(0., f32::max);
                    (line, beside)
                };
                let edges = [
                    edge(&|i| pixels[0][i], right + 1, x),
                    edge(&|i| pixels[i][right], bottom + 1, y),
                    edge(&|i| pixels[bottom][i], right + 1, x),
                    edge(&|i| pixels[i][0], bottom + 1, y),
                ];
                let node = code >= 0xf5ee;
                for (index, (line, beside)) in edges.into_iter().enumerate() {
                    let joins = joined(code)[index];
                    let name = ["top", "right", "bottom", "left"][index];
                    if joins {
                        assert!(line > 0.85, "U+{code:X} misses its {name}: {line}");
                    }
                    // A node's circle touches the sides of its cell.
                    if !joins && !node {
                        assert!(line < 0.15, "U+{code:X} reaches its {name}: {line}");
                    }
                    if !node {
                        assert!(beside < 0.6, "U+{code:X} strays at its {name}: {beside}");
                    }
                }
                if node {
                    let centre = pixels[y + stroke / 2][x + stroke / 2];
                    if code.is_multiple_of(2) {
                        assert!(centre > 0.95, "U+{code:X} is filled: {centre}");
                    } else if cell.width >= 16 {
                        assert!(centre < 0.05, "U+{code:X} is hollow: {centre}");
                    }
                }
            }
        }
    }
    for symbol in [
        "\u{f5cf}",
        "\u{f60e}",
        "\u{f5d2}x",
        "\u{f5d0}x",
        "x",
        "─",
        "é",
    ] {
        assert!(Sprite::from_symbol(symbol).is_none(), "{symbol:?}");
    }
    for symbol in ["\u{f5cf}", "\u{f60e}", "\u{f5d0}x"] {
        assert!(Graphic::from_symbol(symbol).is_none(), "{symbol:?}");
    }
}

/// herdr-app #1836: lazygit's graph came out as missing-glyph boxes.
#[gpui::test]
fn issue_1836_a_commit_graph_is_drawn_without_asking_the_font(cx: &mut TestAppContext) {
    let graph = (0xf5d0..=0xf60d)
        .filter_map(char::from_u32)
        .map(String::from)
        .collect::<Vec<_>>();
    assert_eq!(graph.len(), 62);
    let painter = paint(graph, cx);
    assert_eq!(painter.glyphs.len(), 0, "a cell went to the font");
    // Two are plain lines, drawn as `─` and `│` are; the rest are shapes.
    let foreground = rgb(Theme::default().foreground);
    assert_eq!(painter.painted_separators.len(), 60);
    for (index, (bounds, color)) in painter.painted_separators.iter().enumerate() {
        let left = px((index + 2) as f32 * 10.);
        assert_eq!(
            *bounds,
            Bounds::new(point(left, px(0.)), size(px(10.), px(20.)))
        );
        assert_eq!(*color, foreground);
    }
    let rectangles = |symbol: &str| {
        let mut rects = Vec::new();
        if let Some(graphic) = Graphic::from_symbol(symbol) {
            let cell = Bounds::new(point(px(3.27), px(7.13)), size(px(8.53), px(20.7)));
            graphic.rectangles(cell, 2., |rect| rects.push(rect));
        }
        rects
    };
    assert!(!rectangles("─").is_empty());
    assert_eq!(rectangles("\u{f5d0}"), rectangles("─"));
    assert_eq!(rectangles("\u{f5d1}"), rectangles("│"));
}

/// Hostile output with every shape at many zooms keeps a bounded set.
#[gpui::test]
fn the_set_of_shapes_is_bounded(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Empty);
    let painted = std::rc::Rc::new(std::cell::Cell::new((0, 0)));
    let seen = painted.clone();
    cx.draw(Point::default(), size(px(800.), px(100.)), |_, _| {
        canvas(
            |_, _, _| (),
            move |_, _, window, cx| {
                let mut sprites = sprite::Sprites::default();
                let (mut drawn, mut most) = (0, 0);
                for zoom in 0..12 {
                    for code in 0xf5d2..=0xf60d {
                        let cell = size(px(6. + zoom as f32), px(12. + zoom as f32));
                        let bounds = Bounds::new(Point::default(), cell);
                        let ink = rgb(0xffffff);
                        let at = Point::default();
                        let done = sprites.paint(sprite(code), at, bounds, ink, window, cx);
                        drawn += usize::from(done.is_some());
                        most = most.max(sprites.len());
                    }
                }
                seen.set((drawn, most));
            },
        )
        .size_full()
    });
    let (drawn, most) = painted.get();
    assert_eq!(drawn, 720, "each is drawn, kept or not");
    assert!((60..=512).contains(&most), "{most} kept");
}
