// Modified from shin1ohno/herdr-gpui crates/sheprd-gpui/src/terminal_painter/graphics/tests.rs at 398c132a06723a0cc1494842a34666d173ec0200
use super::*;
use gpui::size;

mod separators;

fn rectangles(symbol: &str, cell: Bounds<Pixels>, scale: f32) -> Vec<Bounds<Pixels>> {
    let mut result = Vec::new();
    let Some(graphic) = Graphic::from_symbol(symbol) else {
        panic!("unsupported fixture {symbol}");
    };
    graphic.rectangles(cell, scale, |rect| result.push(rect));
    result
}

fn covered(rects: &[Bounds<Pixels>], x: f32, y: f32) -> bool {
    rects
        .iter()
        .any(|r| px(x) >= r.left() && px(x) < r.right() && px(y) >= r.top() && px(y) < r.bottom())
}

#[test]
fn input_border_has_no_row_gaps_at_fractional_sizes_and_scales() {
    for scale in [1., 1.25, 1.5, 2., 3.] {
        for (width, height) in [(8., 20.), (8.53, 20.7), (12.81, 30.5)] {
            for symbol in ["▏", "▎", "│", "┃", "█"] {
                let mut all = Vec::new();
                let origin = point(px(3.27), px(7.13));
                for row in 0..10 {
                    all.extend(rectangles(
                        symbol,
                        Bounds::new(
                            origin + point(px(0.), px(row as f32 * height)),
                            size(px(width), px(height)),
                        ),
                        scale,
                    ));
                }
                let x = f32::from(all[0].left()) + 0.5 / scale;
                let start = (f32::from(origin.y) * scale).round() as i32;
                let end = ((f32::from(origin.y) + 10. * height) * scale).round() as i32;
                for y in start..end {
                    assert!(
                        covered(&all, x, (y as f32 + 0.5) / scale),
                        "gap in {symbol} at pixel {y}, scale {scale}, height {height}"
                    );
                }
            }
        }
    }
}

#[test]
fn horizontal_strokes_have_no_column_gaps() {
    for scale in [1., 1.25, 1.5, 2., 3.] {
        for symbol in ["─", "━", "▀", "▁", "█"] {
            let mut all = Vec::new();
            for col in 0..10 {
                all.extend(rectangles(
                    symbol,
                    Bounds::new(
                        point(px(3.27 + col as f32 * 8.53), px(7.13)),
                        size(px(8.53), px(20.7)),
                    ),
                    scale,
                ));
            }
            let y = f32::from(all[0].top()) + 0.5 / scale;
            let start = (3.27 * scale).round() as i32;
            let end = ((3.27 + 10. * 8.53) * scale).round() as i32;
            for x in start..end {
                assert!(
                    covered(&all, (x as f32 + 0.5) / scale, y),
                    "gap in {symbol} at {x}, scale {scale}"
                );
            }
        }
    }
}

#[test]
fn block_complements_tile_without_gaps_or_overlap() {
    for scale in [1., 1.25, 2., 3.] {
        let cell = Bounds::new(point(px(3.27), px(7.13)), size(px(8.53), px(20.7)));
        let full = rectangles("█", cell, scale);
        for symbols in [["▀", "▄"], ["▌", "▐"], ["▛", "▗"], ["▚", "▞"], ["▙", "▝"]]
        {
            let first = rectangles(symbols[0], cell, scale);
            let second = rectangles(symbols[1], cell, scale);
            for y in 0..80 {
                for x in 0..40 {
                    let x = (x as f32 + 0.5) / scale;
                    let y = (y as f32 + 0.5) / scale;
                    let a = covered(&first, x, y);
                    let b = covered(&second, x, y);
                    assert!(!(a && b), "overlap in {symbols:?}");
                    assert_eq!(a || b, covered(&full, x, y), "gap in {symbols:?}");
                }
            }
        }
    }
}

#[test]
fn box_corners_tees_and_mixed_weights_join() {
    let cell = Bounds::new(point(px(0.), px(0.)), size(px(8.), px(16.)));
    // Independent pixel masks, including the center of a mixed-weight joint.
    for (symbol, rows) in [
        ("┌", ["........", "...#####", "...#....", "...#...."]),
        ("┘", ["...#....", "####....", "........", "........"]),
        ("┼", ["...#....", "########", "...#....", "...#...."]),
        ("┝", ["...#....", "...#####", "...#####", "...#...."]),
        ("╋", ["...##...", "########", "########", "...##..."]),
    ] {
        let rects = rectangles(symbol, cell, 1.);
        for (row, y) in [0.5, 7.5, 8.5, 15.5].into_iter().enumerate() {
            for (x, expected) in rows[row].chars().enumerate() {
                assert_eq!(
                    covered(&rects, x as f32 + 0.5, y),
                    expected == '#',
                    "{symbol} at {x}, {y}"
                );
            }
        }
    }
}

#[test]
fn graphics_are_bounded_and_pixel_aligned() {
    for code in 0x2500..=0x259f {
        let Some(ch) = char::from_u32(code) else {
            continue;
        };
        let Some(graphic) = Graphic::from_symbol(&ch.to_string()) else {
            continue;
        };
        for scale in [1., 1.25, 1.5, 2., 3.] {
            let cell = Bounds::new(point(px(3.27), px(7.13)), size(px(8.53), px(20.7)));
            let full = rectangles("█", cell, scale)[0];
            let mut count = 0;
            graphic.rectangles(cell, scale, |r| {
                count += 1;
                let device = |edge: Pixels| (f32::from(edge) * scale).round();
                assert!(
                    device(r.left()) >= device(full.left())
                        && device(r.right()) <= device(full.right()),
                    "{ch} at {scale}: {r:?}"
                );
                assert!(
                    device(r.top()) >= device(full.top())
                        && device(r.bottom()) <= device(full.bottom()),
                    "{ch} at {scale}: {r:?}"
                );
                for edge in [r.left(), r.right(), r.top(), r.bottom()] {
                    let device = f32::from(edge) * scale;
                    assert!((device - device.round()).abs() < 0.0001);
                }
            });
            assert!((1..=4).contains(&count));
        }
    }
}

#[test]
fn ordinary_text_and_unsupported_graphics_keep_font_shaping() {
    for symbol in [
        "",
        "a",
        "界",
        "─\u{301}",
        "█\u{fe0f}",
        "██",
        "╭",
        "╱",
        "═",
        "┆",
        "░",
        "▒",
        "▓",
    ] {
        assert!(Graphic::from_symbol(symbol).is_none(), "{symbol:?}");
    }
    for code in (0x250c..=0x254b)
        .chain(0x2574..=0x2590)
        .chain(0x2594..=0x259f)
    {
        if let Some(ch) = char::from_u32(code) {
            assert!(Graphic::from_symbol(&ch.to_string()).is_some(), "{ch}");
        }
    }
}

/// Expo prints its QR code in sextants, which the bundled font lacks.
#[test]
fn issue_352_a_qr_code_of_sextants_is_drawn_whole() {
    let cell = Bounds::new(point(px(0.), px(0.)), size(px(12.), px(30.)));
    let centres = [
        (3., 5.),
        (9., 5.),
        (3., 15.),
        (9., 15.),
        (3., 25.),
        (9., 25.),
    ];
    let pattern = |code: u32| {
        let ch = char::from_u32(code).unwrap_or_else(|| panic!("{code:x}"));
        let drawn = rectangles(&ch.to_string(), cell, 2.);
        centres.map(|(x, y)| covered(&drawn, x, y))
    };
    // U+1FB15 is BLOCK SEXTANT-1235, U+1FB00 -1 and U+1FB3B -23456.
    assert_eq!(pattern(0x1fb15), [true, true, true, false, true, false]);
    assert_eq!(pattern(0x1fb00), [true, false, false, false, false, false]);
    assert_eq!(pattern(0x1fb3b), [false, true, true, true, true, true]);
    // The block holds every other pattern once, in binary order; the half
    // blocks, the full block and a space are the four it leaves out.
    let bits =
        |pattern: [bool; 6]| (0..6).fold(0_u8, |bits, at| bits | (u8::from(pattern[at]) << at));
    let drawn = (0x1fb00..=0x1fb3b).map(|code| bits(pattern(code)));
    let expected = (1..63).filter(|bits| ![0b01_0101, 0b10_1010].contains(bits));
    assert!(drawn.eq(expected));
}

/// A QR code's dark modules have no light seams between cells or thirds.
#[test]
fn issue_352_sextants_meet_without_seams_at_fractional_sizes() {
    for scale in [1., 1.5, 2., 3.] {
        for (width, height) in [(8.4, 20.), (8.53, 20.7), (7.2, 17.)] {
            let mut all = Vec::new();
            for index in 0..4 {
                let (column, row) = ((index % 2) as f32, (index / 2) as f32);
                let cell = Bounds::new(
                    point(px(3.27 + column * width), px(7.13 + row * height)),
                    size(px(width), px(height)),
                );
                // 1234 over 56 fill the cell between them.
                all.extend(rectangles("\u{1fb0e}", cell, scale));
                all.extend(rectangles("\u{1fb2d}", cell, scale));
            }
            let device = |value: f32| (value * scale).round() as i32;
            for y in device(7.13)..device(7.13 + 2. * height) {
                for x in device(3.27)..device(3.27 + 2. * width) {
                    let at = |value: i32| (value as f32 + 0.5) / scale;
                    assert!(
                        covered(&all, at(x), at(y)),
                        "seam at {x}, {y}, scale {scale}"
                    );
                }
            }
        }
    }
}

#[test]
fn legacy_eighth_blocks_fill_their_part_of_the_cell() {
    let cell = Bounds::new(point(px(0.), px(0.)), size(px(16.), px(32.)));
    for (symbol, [left, top, right, bottom]) in [
        ("\u{1fb70}", [2., 0., 4., 32.]),
        ("\u{1fb75}", [12., 0., 14., 32.]),
        ("\u{1fb76}", [0., 4., 16., 8.]),
        ("\u{1fb7b}", [0., 24., 16., 28.]),
        ("\u{1fb82}", [0., 0., 16., 8.]),
        ("\u{1fb86}", [0., 0., 16., 28.]),
        ("\u{1fb87}", [12., 0., 16., 32.]),
        ("\u{1fb8b}", [2., 0., 16., 32.]),
    ] {
        let expected = Bounds::from_corners(point(px(left), px(top)), point(px(right), px(bottom)));
        assert_eq!(rectangles(symbol, cell, 2.), [expected], "{symbol}");
    }
    for font_drawn in ["\u{1fb3c}", "\u{1fb7c}", "\u{1fb8c}", "🚀"] {
        assert!(Graphic::from_symbol(font_drawn).is_none(), "{font_drawn}");
    }
}

/// herdr-app #241: rounded corners and dashed lines never take the square or
/// solid quads of the character they resemble.
#[test]
fn issue_241_rounded_corners_and_dashed_lines_are_not_drawn_square_or_solid() {
    for (symbols, twin) in [
        ("╭", "┌"),
        ("╮", "┐"),
        ("╯", "┘"),
        ("╰", "└"),
        ("┄┈╌", "─"),
        ("┅┉╍", "━"),
        ("┆┊╎", "│"),
        ("┇┋╏", "┃"),
    ] {
        assert!(matches!(
            Graphic::from_symbol(twin),
            Some(Graphic::Lines(_))
        ));
        for symbol in symbols.chars() {
            // No quads stand in for it: the font draws its curve or its gaps.
            let drawn = Graphic::from_symbol(&symbol.to_string());
            assert!(drawn.is_none(), "{symbol} is drawn as {twin}");
        }
    }
}
