//! What Settings › Display changes of a painted terminal.
use super::*;
use crate::settings::terminal_look::{CursorStyle, TerminalLook};
use sheprd_client::{
    SurfaceImages,
    protocol::{
        CursorState, SurfaceGraphicsAsset, SurfaceGraphicsAssetKey, SurfaceGraphicsFormat,
        SurfaceGraphicsPlacement, SurfaceGraphicsSource, SurfaceGraphicsTarget,
    },
};
use std::{cell::RefCell, rc::Rc};

type Shared = Rc<RefCell<TerminalPainter>>;
type Images = (Arc<SurfaceImages>, Arc<[SurfaceGraphicsPlacement]>);

const CURSOR: u32 = 0xd8dee9;

fn image() -> Images {
    let key = SurfaceGraphicsAssetKey {
        source: SurfaceGraphicsSource::Terminal {
            target: SurfaceGraphicsTarget::Pane {
                pane_id: "p1".into(),
            },
            image_id: 1,
        },
        image_width: 1,
        image_height: 1,
        format: SurfaceGraphicsFormat::Rgba,
        data_len: 4,
        data_fingerprint: 1,
    };
    let placement = SurfaceGraphicsPlacement {
        asset: key.clone(),
        logical_placement_id: 1,
        x: 0,
        y: 0,
        cols: 1,
        rows: 1,
        source_x: 0,
        source_y: 0,
        source_width: 0,
        source_height: 0,
        x_offset: 0,
        y_offset: 0,
        z: 0,
        scrollback_offset: 0,
    };
    let asset = SurfaceGraphicsAsset {
        key,
        data: vec![1, 2, 3, 255],
    };
    (
        Arc::new([asset].into_iter().collect()),
        Arc::from([placement]),
    )
}

/// The quads of `frame` painted at the origin with 10x20 cells.
fn quads(
    painter: &Shared,
    frame: &FrameData,
    images: Option<&Images>,
    cx: &mut VisualTestContext,
) -> Vec<(Bounds<ScaledPixels>, Background)> {
    quads_of(painter, frame, images, 20., cx)
}

/// The same with rows of `height`. Paints twice, so an image that was asked
/// for has been decoded.
fn quads_of(
    painter: &Shared,
    frame: &FrameData,
    images: Option<&Images>,
    height: f32,
    cx: &mut VisualTestContext,
) -> Vec<(Bounds<ScaledPixels>, Background)> {
    for _ in 0..2 {
        let (painter, frame, images) = (painter.clone(), frame.clone(), images.cloned());
        cx.draw(Point::default(), size(px(200.), px(200.)), |_, _| {
            canvas(
                |_, _, _| (),
                move |_, _, window, cx| {
                    let mut painter = painter.borrow_mut();
                    painter.set_appearance(14., height, Theme::default());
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
                        images.as_ref().map(|(images, placements)| PlacedImages {
                            placements,
                            images,
                            ready: &[],
                            target: ImageTarget::Main,
                        }),
                        window,
                        cx,
                    );
                    painter.paint_link(&frame, Point::default(), 10., &[(0, 0..2)], window);
                },
            )
            .size_full()
        });
        cx.run_until_parked();
    }
    cx.update(|window, _| {
        let quads = window.painted_quads();
        quads
            .iter()
            .map(|quad| (quad.bounds, quad.background))
            .collect()
    })
}

fn at(x: f32, y: f32, width: f32, height: f32, cx: &mut VisualTestContext) -> Bounds<ScaledPixels> {
    let scale = cx.update(|window, _| window.scale_factor());
    Bounds::new(point(px(x), px(y)), size(px(width), px(height))).scale(scale)
}

fn cursor(x: u16, y: u16, shape: u8) -> Option<CursorState> {
    Some(CursorState {
        x,
        y,
        visible: true,
        shape,
    })
}

#[gpui::test]
fn issue_1166_hidden_text_leaves_colors_and_the_cursor(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Empty);
    let colored = |symbol, bg: u32, modifier| CellData {
        bg: 0x0200_0000 | bg,
        modifier,
        ..cell(symbol)
    };
    // An underlined letter and a drawn line are text too.
    let frame = FrameData {
        width: 4,
        height: 1,
        cells: vec![
            colored("a", 0x123456, UNDERLINE),
            colored("b", 0x654321, 0),
            colored("\u{2500}", 0x111111, 0),
            colored("\u{e0b0}", 0x222222, 0),
        ],
        cursor: cursor(0, 0, 0),
        hyperlinks: vec![],
        graphics: vec![],
    };
    let images = image();
    let shown = Shared::default();
    let with_text = quads(&shown, &frame, Some(&images), cx);
    assert!(shown.borrow().glyphs.len() >= 2);
    assert_eq!(shown.borrow().painted_images.len(), 1);

    let hidden = Shared::default();
    let look = TerminalLook {
        text_hidden: true,
        ..TerminalLook::default()
    };
    hidden.borrow_mut().set_look(look, true);
    painted::take();
    let without = quads(&hidden, &frame, Some(&images), cx);
    let cell = |x, cx: &mut VisualTestContext| at(x, 0., 10., 20., cx);
    let expected: Vec<(_, Background)> = vec![
        (cell(0., cx), rgb(0x123456).into()),
        (cell(10., cx), rgb(0x654321).into()),
        (cell(20., cx), rgb(0x111111).into()),
        (cell(30., cx), rgb(0x222222).into()),
        (cell(0., cx), rgba((CURSOR << 8) | 0x80).into()),
    ];
    assert_eq!(without, expected);
    assert!(with_text.len() > without.len(), "underline, link and line");
    assert_eq!(hidden.borrow().glyphs.len(), 0);
    assert_eq!(painted::take(), []);
    assert!(hidden.borrow().painted_separators.is_empty());
    assert!(hidden.borrow().painted_images.is_empty());
    assert_eq!(hidden.borrow().images.kept(), (0, 0), "nothing decoded");
}

/// A composition is text of the terminal's line, too.
#[gpui::test]
fn issue_1166_hidden_text_hides_what_the_ime_composes(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Empty);
    let paint = |text_hidden, cx: &mut VisualTestContext| {
        cx.draw(Point::default(), size(px(200.), px(200.)), |_, _| {
            canvas(
                |_, _, _| (),
                move |_, _, window, _| {
                    let mut painter = TerminalPainter::default();
                    let look = TerminalLook {
                        text_hidden,
                        ..TerminalLook::default()
                    };
                    painter.set_look(look, true);
                    let grid = Bounds::new(Point::default(), size(px(200.), px(20.)));
                    painter.paint_composition("abc", grid.origin, grid, &font("Menlo"), window);
                },
            )
            .size_full()
        });
        cx.update(|window, _| window.painted_quads().len())
    };
    assert!(paint(false, cx) > 0, "its ground and underline");
    assert_eq!(paint(true, cx), 0);
}

#[gpui::test]
fn issue_1121_the_chosen_cursor_stands_in_for_none(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Empty);
    let mut drawn = |chosen: CursorStyle, shape, lit| {
        let painter = Shared::default();
        let look = TerminalLook {
            cursor: chosen,
            ..TerminalLook::default()
        };
        painter.borrow_mut().set_look(look, lit);
        let frame = FrameData {
            width: 10,
            height: 3,
            cells: vec![cell(" "); 30],
            cursor: cursor(2, 1, shape),
            hyperlinks: vec![],
            graphics: vec![],
        };
        let color = Background::from(rgba((CURSOR << 8) | 0x80));
        let quads = quads(&painter, &frame, None, cx);
        let found = quads.into_iter().filter(|(_, ground)| *ground == color);
        let scale = cx.update(|window, _| window.scale_factor());
        found
            .map(|(bounds, _)| {
                [
                    bounds.origin.x,
                    bounds.origin.y,
                    bounds.size.width,
                    bounds.size.height,
                ]
                .map(|side| side.0 / scale)
            })
            .collect::<Vec<_>>()
    };
    let (block, bar, underline) = (
        [20., 20., 10., 20.],
        [20., 20., 2., 20.],
        [20., 38., 10., 2.],
    );
    for (chosen, own) in [
        (CursorStyle::Block, block),
        (CursorStyle::Bar, bar),
        (CursorStyle::Underline, underline),
    ] {
        for (shape, expected) in [
            (0, own),
            (1, block),
            (2, block),
            (3, underline),
            (4, underline),
            (5, bar),
            (6, bar),
        ] {
            assert_eq!(drawn(chosen, shape, true), [expected], "{chosen:?} {shape}");
        }
        assert!(drawn(chosen, 0, false).is_empty(), "the dark half");
    }
}

/// The lines and prompt shapes drawn as rectangles or pictures, the images
/// and the letters all take the row height of the setting.
#[gpui::test]
fn issue_66_drawn_shapes_images_and_letters_keep_to_the_rows(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Empty);
    // In both rows a vertical line, a prompt arrow and a letter.
    let row = ["\u{2502}", "\u{e0b0}", "g"].map(cell);
    let frame = FrameData {
        width: 3,
        height: 2,
        cells: row.iter().chain(&row).cloned().collect(),
        cursor: None,
        hyperlinks: vec![],
        graphics: vec![],
    };
    let (images, placements) = image();
    let mut placement = placements[0].clone();
    placement.rows = 2;
    let images = (images, Arc::from([placement]));
    for height in [16., 20., 28.] {
        let painter = Shared::default();
        let quads = quads_of(&painter, &frame, Some(&images), height, cx);
        let painter = painter.borrow();
        let line = quads.iter().filter(|(bounds, _)| {
            bounds.size.width < at(0., 0., 5., 1., cx).size.width && bounds.size.height.0 > 2.
        });
        let mut line: Vec<_> = line.map(|(bounds, _)| *bounds).collect();
        line.sort_by(|a, b| a.top().0.total_cmp(&b.top().0));
        let whole = at(0., 0., 10., 2. * height, cx);
        let ends = line.first().zip(line.last());
        let (first, last) = ends.unwrap_or_else(|| panic!("no line at {height}"));
        assert_eq!((first.top(), last.bottom()), (whole.top(), whole.bottom()));
        for pair in line.windows(2) {
            assert!(pair[1].top() <= pair[0].bottom(), "a gap at {height}");
        }
        let arrows: Vec<_> = painter
            .painted_separators
            .iter()
            .map(|(at, _)| *at)
            .collect();
        for y in [0., height] {
            let cell = Bounds::new(point(px(10.), px(y)), size(px(10.), px(height)));
            assert!(arrows.contains(&cell), "{arrows:?} at {height}");
        }
        let picture = Bounds::new(Point::default(), size(px(10.), px(2. * height)));
        assert_eq!(painter.painted_images.last(), Some(&(0, picture)));
        let letters: Vec<_> = painter
            .painted_glyphs
            .iter()
            .map(|glyph| f32::from(glyph.baseline.y))
            .collect();
        assert!(letters.len() >= 2);
        let (upper, lower) = (letters[0], letters[1]);
        assert!((lower - upper - height).abs() < 0.01, "{letters:?}");
    }
}
