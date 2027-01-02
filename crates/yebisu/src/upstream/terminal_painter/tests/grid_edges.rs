// Modified from shin1ohno/herdr-gpui crates/sheprd-gpui/src/terminal_painter/tests/grid_edges.rs at 398c132a06723a0cc1494842a34666d173ec0200
use super::*;

fn row(colors: &[u32], modifier: u16) -> FrameData {
    FrameData {
        width: colors.len() as u16,
        height: 1,
        cells: colors
            .iter()
            .map(|&bg| CellData {
                fg: 0x02_abcdef,
                bg: 0x0200_0000 | bg,
                modifier,
                ..cell(" ")
            })
            .collect(),
        cursor: None,
        hyperlinks: vec![],
        graphics: vec![],
    }
}

#[test]
fn only_a_last_row_without_separators_continues_below_the_grid() {
    // A full-screen app's status line, whatever its colors.
    assert!(!last_row_has_separator(&row(&[0x111111, 0x222222, 0], 0)));
    let mut prompt = row(&[0xd79921, 0x689d6a, 0], 0);
    prompt.cells[1].symbol = "\u{e0b4}".into();
    assert!(last_row_has_separator(&prompt));
    // Only the last row matters.
    let mut two_rows = row(&[0, 0, 0, 0], 0);
    (two_rows.width, two_rows.height) = (2, 2);
    two_rows.cells[0].symbol = "\u{e0b0}".into();
    assert!(!last_row_has_separator(&two_rows));
    two_rows.cells[3].symbol = "\u{e0b6}".into();
    assert!(last_row_has_separator(&two_rows));
    let empty = FrameData {
        height: 0,
        cells: vec![],
        ..row(&[0], 0)
    };
    assert!(!last_row_has_separator(&empty));
}

/// Paints one row at a fractional cell width where rebuilding a right edge as
/// left + width crosses a 2x rounding tie, then returns its painted quads.
fn paint_row(
    cx: &mut VisualTestContext,
    frame: FrameData,
    highlights: Vec<Highlight>,
    (x, cell_width): (f32, f32),
) -> Vec<Quad> {
    cx.draw(Point::default(), size(px(1920.), px(100.)), |_, _| {
        canvas(
            |_, _, _| (),
            move |_, _, window, cx| {
                let mut painter = TerminalPainter::default();
                painter.set_appearance(14., 40., Theme::default());
                painter.paint_frame(
                    &frame,
                    point(px(x), px(8.)),
                    None,
                    Ground::Opaque,
                    cell_width,
                    &font("Menlo"),
                    &highlights,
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
    cx.update(|window, _| window.painted_quads())
}

#[gpui::test]
fn highlight_tints_share_the_background_edges(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Empty);
    let colors: Vec<u32> = (0..51)
        .map(|x| if x < 12 { 0x57858b } else { 0xd2a241 })
        .collect();
    let tint = Tint::Selection.color(&Theme::default());
    let quads = paint_row(
        cx,
        row(&colors, 0),
        vec![Highlight {
            row: 0,
            columns: 12..50,
            tint: Tint::Selection,
        }],
        (17., 8.015),
    );
    let (tints, backgrounds): (Vec<_>, Vec<_>) = quads
        .iter()
        .partition(|quad| quad.background == tint.into());
    assert_eq!(tints.len(), 1);
    let second = backgrounds
        .iter()
        .find(|quad: &&&Quad| quad.background == rgb(0xd2a241).into())
        .map(|quad| quad.bounds.left());
    assert_eq!(Some(tints[0].bounds.left()), second);
    // Column 50's absolute edge, the one the old left + width arithmetic missed.
    cx.update(|window, _| {
        let edge = window
            .pixel_snap(px(17. + 50. * 8.015))
            .scale(window.scale_factor());
        assert_eq!(tints[0].bounds.right(), edge);
    });
}

#[gpui::test]
fn underline_runs_have_no_seams(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Empty);
    for x in [0., 3., 3.25, 17.] {
        for cell_width in [8.015, 23.750_002] {
            // As many cells as the test window's 1920 px show.
            let cells = vec![0; ((1900. - x) / cell_width) as usize];
            let count = cells.len();
            let mut quads = paint_row(cx, row(&cells, UNDERLINE), vec![], (x, cell_width));
            quads.retain(|quad| quad.background == rgb(0xabcdef).into());
            quads.sort_by_key(|quad| quad.bounds.left());
            assert_eq!(quads.len(), count);
            for pair in quads.windows(2) {
                assert_eq!(
                    pair[0].bounds.right(),
                    pair[1].bounds.left(),
                    "origin={x} width={cell_width}"
                );
            }
        }
    }
}

#[gpui::test]
fn selection_fill_is_the_canvas_tint(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Empty);
    let canvas_tint = Rgba {
        r: 136. / 255.,
        g: 192. / 255.,
        b: 208. / 255.,
        a: 0.38,
    };
    let quads = paint_row(
        cx,
        row(&[0x101419; 4], 0),
        vec![Highlight {
            row: 0,
            columns: 1..3,
            tint: Tint::Selection,
        }],
        (0., 10.),
    );
    assert!(
        quads
            .iter()
            .any(|quad| quad.background == canvas_tint.into())
    );
}

/// Neovim sets DECSCUSR 1 to 6: a block, an underline and a bar, each
/// blinking and steady.
#[gpui::test]
fn review_12581314086_the_cursor_takes_the_shape_a_program_asks_for(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Empty);
    let tint: Background = rgba((Theme::default().cursor << 8) | 0x80).into();
    for (shape, x, y, width, height) in [
        (0, 10., 0., 10., 40.),
        (1, 10., 0., 10., 40.),
        (2, 10., 0., 10., 40.),
        (3, 10., 38., 10., 2.),
        (4, 10., 38., 10., 2.),
        (5, 10., 0., 2., 40.),
        (6, 10., 0., 2., 40.),
    ] {
        let mut frame = row(&[0x101419; 3], 0);
        frame.cursor = Some(sheprd_client::protocol::CursorState {
            x: 1,
            y: 0,
            visible: true,
            shape,
        });
        let quads = paint_row(cx, frame, vec![], (0., 10.));
        let cursors: Vec<_> = quads.iter().filter(|q| q.background == tint).collect();
        assert_eq!(cursors.len(), 1, "shape {shape}");
        let scale = cx.update(|window, _| window.scale_factor());
        let expected =
            Bounds::new(point(px(x), px(8. + y)), size(px(width), px(height))).scale(scale);
        assert_eq!(cursors[0].bounds, expected, "shape {shape}");
    }
}
