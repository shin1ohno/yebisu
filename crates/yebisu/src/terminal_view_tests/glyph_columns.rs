//! Where glyphs land on the grid, read from what `paint_glyphs` paints.
use super::*;

/// The glyphs of one row painted at `x` with `cell_width`, and the symbols
/// the painter shaped for it.
fn row(
    cx: &mut TestAppContext,
    cells: Vec<CellData>,
    (x, cell_width): (f32, f32),
) -> (Vec<painted::Glyph>, Vec<String>) {
    let (_, cx) = cx.add_window_view(|_, _| Empty);
    let painter = std::rc::Rc::new(std::cell::RefCell::new(TerminalPainter::default()));
    let drawn = painter.clone();
    let frame = FrameData {
        width: u16::try_from(cells.len()).unwrap_or_else(|e| panic!("{e}")),
        height: 1,
        cells,
        cursor: None,
        hyperlinks: vec![],
        graphics: vec![],
    };
    painted::take();
    cx.draw(Point::default(), size(px(2000.), px(100.)), |_, _| {
        canvas(
            |_, _, _| (),
            move |_, _, window, cx| {
                drawn.borrow_mut().paint_frame(
                    &frame,
                    point(px(x), px(0.)),
                    None,
                    Ground::Opaque,
                    cell_width,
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
    let symbols = painter
        .borrow()
        .glyphs
        .iter()
        .map(|(_, symbol, _)| symbol)
        .collect();
    (painted::take(), symbols)
}

/// The cells are wider than the face's own advance (8.4 pt here), so glyphs
/// shaped together, as a ligature is, would leave their columns.
#[gpui::test]
fn issue_1949_ligature_characters_stay_in_their_own_columns(cx: &mut TestAppContext) {
    for text in ["a -- b", "a -> b", "a == b", "a === b"] {
        let cells = text
            .chars()
            .map(|c| cell(c.encode_utf8(&mut [0; 4])))
            .collect();
        let (glyphs, symbols) = row(cx, cells, (0., 10.));
        let expected: Vec<_> = text
            .char_indices()
            .filter(|(_, c)| *c != ' ')
            .map(|(column, _)| (px(column as f32 * 10.), false))
            .collect();
        assert_eq!(glyphs, expected, "{text}");
        assert!(
            symbols.iter().all(|symbol| symbol.chars().count() == 1),
            "{text}: shaped {symbols:?}"
        );
    }
}

/// GPUI rounds a glyph's x to a quarter device pixel, so an eighth is all a
/// column may be off, however far along the row it is.
#[gpui::test]
fn issue_1078_glyphs_stay_within_an_eighth_pixel_of_their_column(cx: &mut TestAppContext) {
    let (origin, cell_width) = (17., 8.43);
    let (glyphs, _) = row(cx, vec![cell("x"); 201], (origin, cell_width));
    assert_eq!(glyphs.len(), 201);
    for scale in [1., 2.] {
        for (column, (x, _)) in glyphs.iter().enumerate() {
            let device = (f64::from(f32::from(*x)) * scale * 4.).round() / 4.;
            let exact = (f64::from(origin) + column as f64 * f64::from(cell_width)) * scale;
            assert!(
                (device - exact).abs() <= 0.125 + 1e-3,
                "column {column} at {scale}x: {device}, not {exact}"
            );
        }
    }
}

/// The part of the report the painter decides; whether iPadOS finds the
/// emoji face for the terminal font needs the Simulator.
#[gpui::test]
fn issue_844_a_leading_emoji_paints_in_colour_in_regular_and_bold(cx: &mut TestAppContext) {
    for modifier in [0, BOLD] {
        let styled = |symbol: &str| CellData {
            modifier,
            ..cell(symbol)
        };
        let skip = CellData {
            skip: true,
            ..styled("")
        };
        let cells = vec![
            styled("\u{1f449}"),
            skip.clone(),
            styled(" "),
            styled("n"),
            styled("\u{1f449}"),
            skip,
        ];
        let (glyphs, _) = row(cx, cells, (0., 10.));
        assert_eq!(
            glyphs,
            [(px(0.), true), (px(30.), false), (px(40.), true)],
            "modifier {modifier}"
        );
    }
}
