//! Issue #357: text stays readable inside a selection and every other tint.
use super::*;
use crate::terminal_painter::{area::whole, ink::Inks};
use crate::theme_picker::SUPPORTED;

const PALETTE: u32 = 0x0100_0000;
const RGB: u32 = 0x0200_0000;
const TINTS: [&[Tint]; 6] = [
    &[Tint::Selection],
    &[Tint::Match],
    &[Tint::CurrentMatch],
    &[Tint::CopyCursor],
    &[Tint::Match, Tint::Selection],
    &[Tint::Selection, Tint::CopyCursor],
];

/// The WCAG ratio, written out here rather than taken from the code under test.
fn ratio(a: u32, b: u32) -> f64 {
    let light = |rgb: u32| {
        [(16, 0.2126), (8, 0.7152), (0, 0.0722)]
            .map(|(shift, share)| {
                let value = f64::from((rgb >> shift) & 0xff) / 255.;
                share
                    * if value <= 0.04045 {
                        value / 12.92
                    } else {
                        ((value + 0.055) / 1.055).powf(2.4)
                    }
            })
            .iter()
            .sum::<f64>()
    };
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn blend(ground: u32, tint: Rgba) -> u32 {
    [(16, tint.r), (8, tint.g), (0, tint.b)]
        .iter()
        .map(|(shift, tinted)| {
            let under = f64::from((ground >> shift) & 0xff);
            let alpha = f64::from(tint.a);
            let mixed = f64::from(*tinted) * 255. * alpha + under * (1. - alpha);
            (mixed.round() as u32) << shift
        })
        .sum()
}

fn row(cells: Vec<CellData>) -> FrameData {
    FrameData {
        width: cells.len() as u16,
        height: 1,
        cells,
        cursor: None,
        hyperlinks: vec![],
        graphics: vec![],
    }
}

fn over_all(frame: &FrameData, tints: &[Tint]) -> Vec<Highlight> {
    tints
        .iter()
        .map(|tint| Highlight {
            row: 0,
            columns: 0..frame.width,
            tint: *tint,
        })
        .collect()
}

fn themes() -> Vec<Theme> {
    let mut themes: Vec<_> = SUPPORTED
        .iter()
        .map(|palette| Theme::from_palette(*palette))
        .collect();
    // The report's theme, where the foreground itself fails on the tint, and
    // a light one: the rule is not tuned to the two shipped palettes.
    themes.push(Theme {
        background: 0x7f7f7f,
        foreground: 0xbbbbbb,
        primary: 0xb5d5ff,
        ..Theme::default()
    });
    themes.push(Theme {
        background: 0xffffff,
        foreground: 0x202020,
        cursor: 0x202020,
        ..Theme::default()
    });
    themes
}

/// The report: with the default colours a selected palette 8 comment had a
/// contrast of 1.07 and dim text 1.79.
#[test]
fn issue_357_selected_text_is_readable_in_every_color() {
    let colors: Vec<u32> = std::iter::once(0)
        .chain((0..256).map(|index| PALETTE | index))
        .chain([0x000000, 0x3e555f, 0x7f7f7f, 0x808080, 0xffffff].map(|rgb| RGB | rgb))
        .collect();
    let backgrounds = [
        0,
        PALETTE,
        PALETTE | 3,
        PALETTE | 7,
        PALETTE | 8,
        RGB | 0x808080,
    ];
    for theme in themes() {
        for bg in backgrounds {
            for modifier in [0, BOLD, DIM, REVERSED, DIM | REVERSED] {
                let cells: Vec<_> = colors
                    .iter()
                    .map(|fg| CellData {
                        fg: *fg,
                        bg,
                        modifier,
                        ..cell("x")
                    })
                    .collect();
                let frame = row(cells);
                for tints in TINTS {
                    let inks = Inks::new(&frame, &over_all(&frame, tints), &whole(&frame), &theme);
                    for (index, cell) in frame.cells.iter().enumerate() {
                        let (own, ground) = cell_colors(cell, &theme);
                        let ground = tints
                            .iter()
                            .fold(ground, |ground, tint| blend(ground, tint.color(&theme)));
                        let ink = inks.of(index, cell, &theme);
                        if concealed(cell, &theme) {
                            assert_eq!(ink, ground, "a tint revealed {cell:?} {tints:?}");
                            continue;
                        }
                        let shown = ratio(ink, ground);
                        assert!(
                            shown >= 2.999,
                            "{ink:06x} on {ground:06x} is {shown:.2}: {cell:?} {tints:?}"
                        );
                        if ratio(own, ground) >= 3.001 {
                            assert_eq!(ink, own, "a readable colour changed: {cell:?} {tints:?}");
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn issue_357_text_outside_the_selection_and_concealed_text_keep_their_colors() {
    let theme = Theme::default();
    let dark = CellData {
        fg: PALETTE | 8,
        ..cell("x")
    };
    let hidden = CellData {
        modifier: HIDDEN,
        ..cell("x")
    };
    let frame = row(vec![dark.clone(), dark.clone(), hidden.clone()]);
    let selection = [Highlight {
        row: 0,
        columns: 1..3,
        tint: Tint::Selection,
    }];
    let inks = Inks::new(&frame, &selection, &whole(&frame), &theme);
    // Its own is what it is drawn in: readable on its background (issue 173).
    assert_eq!(inks.of(0, &dark, &theme), cell_colors(&dark, &theme).0);
    assert_eq!(inks.of(1, &dark, &theme), theme.foreground);
    // The cell's own background would show on the tint.
    assert_eq!(
        inks.of(2, &hidden, &theme),
        blend(
            cell_colors(&hidden, &theme).1,
            Tint::Selection.color(&theme)
        ),
        "a selection revealed concealed text"
    );
}

/// A line or a block meets the colours beside it, so it is not recoloured to
/// be read; a concealed one stays concealed.
#[test]
fn issue_357_a_drawing_keeps_its_color_in_a_selection() {
    let mut theme = Theme::default();
    let line = CellData {
        fg: PALETTE | 8,
        ..cell("─")
    };
    let hidden = CellData {
        modifier: HIDDEN,
        ..line.clone()
    };
    let frame = row(vec![line.clone(), hidden.clone()]);
    let selection = over_all(&frame, &[Tint::Selection]);
    let inks = Inks::new(&frame, &selection, &whole(&frame), &theme);
    assert_eq!(inks.of(0, &line, &theme), theme.palette[8]);
    let ground = blend(theme.background, Tint::Selection.color(&theme));
    assert_eq!(inks.of(1, &hidden, &theme), ground);
    theme.selected.foreground = Some(0xffffff);
    assert_eq!(inks.of(0, &line, &theme), 0xffffff, "the theme's own");
}

/// The colours that reach the window: the glyphs, and an underline with them.
#[gpui::test]
fn issue_357_the_selected_glyph_and_its_underline_are_painted_readable(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Empty);
    let painter = std::rc::Rc::new(std::cell::RefCell::new(TerminalPainter::default()));
    let painted = painter.clone();
    cx.draw(Point::default(), size(px(200.), px(100.)), |_, _| {
        canvas(
            |_, _, _| (),
            move |_, _, window, cx| {
                let dark = CellData {
                    fg: PALETTE | 8,
                    modifier: UNDERLINE,
                    ..cell("x")
                };
                let frame = row(vec![dark.clone(), dark]);
                let selection = [Highlight {
                    row: 0,
                    columns: 1..2,
                    tint: Tint::Selection,
                }];
                painted.borrow_mut().paint_frame(
                    &frame,
                    Point::default(),
                    None,
                    Ground::Opaque,
                    10.,
                    &font("Menlo"),
                    &selection,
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
    let theme = Theme::default();
    let dark = CellData {
        fg: PALETTE | 8,
        ..cell("x")
    };
    let own = rgb(cell_colors(&dark, &theme).0);
    let readable = rgb(theme.foreground);
    assert_ne!(own, readable);
    assert_eq!(painter.borrow().painted_text, [(0, own), (1, readable)]);
    for (x, ink) in [(0., own), (10., readable)] {
        let cell = Bounds::new(point(px(x), px(0.)), size(px(10.), px(20.)));
        let given = crate::theme_picker::legibility::glyph_ink(cell);
        assert_eq!(given, Some(ink), "the glyph at {x}");
    }
    cx.update(|window, _| {
        let lines: Vec<_> = window
            .painted_quads()
            .into_iter()
            .filter(|quad| quad.bounds.size.height == px(1.).scale(window.scale_factor()))
            .map(|quad| quad.background)
            .collect();
        assert_eq!(lines, [own.into(), readable.into()]);
    });
}

/// A block recolours its own columns on each row, both halves of a wide
/// character at its edge included, and nothing between them.
#[test]
fn issue_357_a_block_recolors_only_its_own_columns() {
    use crate::terminal_view::selection_shape::Shape;
    let theme = Theme::default();
    let dark = |symbol: &str| CellData {
        fg: PALETTE | 8,
        ..cell(symbol)
    };
    let mut rows = Vec::new();
    for symbols in [["a", "b", "c", "d", "e"], ["a", "日", "", "d", "e"]] {
        rows.extend(symbols.map(dark));
    }
    let mut frame = row(rows);
    (frame.width, frame.height) = (5, 2);
    let selection = crate::handoff::Selection {
        frame: Arc::new(frame.clone()),
        anchor: (2, 0),
        end: (3, 1),
        dragging: false,
    };
    let highlights = Shape::block_highlights(&selection);
    let inks = Inks::new(&frame, &highlights, &whole(&frame), &theme);
    let own = cell_colors(&dark("x"), &theme).0;
    assert_ne!(own, theme.foreground);
    let readable: Vec<usize> = (0..10)
        .filter(|&index| inks.of(index, &frame.cells[index], &theme) == theme.foreground)
        .collect();
    assert_eq!(readable, [2, 3, 6, 7, 8]);
}
