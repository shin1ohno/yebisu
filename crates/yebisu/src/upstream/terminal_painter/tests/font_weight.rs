// Modified from shin1ohno/herdr-gpui crates/sheprd-gpui/src/terminal_painter/tests/font_weight.rs at 398c132a06723a0cc1494842a34666d173ec0200
use super::*;
use crate::theme::bold_font_weight;

/// The terminal face as the config builds it, so these checks follow a
/// `[terminal] weight` setting all the way to the painter.
fn terminal_font(weight: FontWeight) -> Font {
    Font {
        weight,
        ..font("Courier")
    }
}

const REGULAR: usize = 0;

fn bold() -> usize {
    glyphs::style(BOLD)
}

#[test]
fn regular_and_bold_cells_shape_relative_to_the_configured_weight() {
    let font = terminal_font(FontWeight::MEDIUM);
    assert_eq!(font.weight, FontWeight::MEDIUM);
    assert_eq!(
        glyphs::styled_font(&font, REGULAR).weight,
        FontWeight::MEDIUM
    );
    assert_eq!(
        glyphs::styled_font(&font, bold()).weight,
        bold_font_weight(FontWeight::MEDIUM)
    );
    // Italic keeps the weight; bold italic takes both.
    let bold_italic = glyphs::styled_font(&font, glyphs::style(BOLD | ITALIC));
    assert_eq!(
        glyphs::styled_font(&font, glyphs::style(ITALIC)).weight,
        FontWeight::MEDIUM
    );
    assert_eq!(bold_italic.weight, FontWeight::EXTRA_BOLD);
    assert_eq!(bold_italic.style, FontStyle::Italic);

    // The default config draws as it always has: regular, and bold at bold.
    let font = gpui::font("Courier");
    assert_eq!(
        glyphs::styled_font(&font, REGULAR).weight,
        FontWeight::NORMAL
    );
    assert_eq!(glyphs::styled_font(&font, bold()).weight, FontWeight::BOLD);
}

/// Bold CJK falls back to a system face whose bold is far heavier than its
/// regular, so it keeps the configured weight; Latin beside it stays bold.
#[test]
fn issue_1035_bold_cjk_keeps_the_configured_weight() {
    let shaped = |weight, symbol: &str, modifier| {
        let cell = CellData {
            modifier,
            ..cell(symbol)
        };
        glyphs::styled_font(&terminal_font(weight), glyphs::cell_style(&cell))
    };
    for (weight, bold) in [
        (FontWeight::NORMAL, FontWeight::BOLD),
        (FontWeight::MEDIUM, FontWeight::EXTRA_BOLD),
    ] {
        // The halfwidth kana and Hangul fall back to the same faces.
        for symbol in ["粗", "あ", "한", "が", "ｱ", "ｶﾞ", "ﾡ"] {
            assert_eq!(shaped(weight, symbol, BOLD).weight, weight, "{symbol}");
            let slanted = shaped(weight, symbol, BOLD | ITALIC);
            assert_eq!(slanted.weight, weight, "{symbol}");
            assert_eq!(slanted.style, FontStyle::Italic, "{symbol}");
        }
        for symbol in ["v", "é", "\u{2026}"] {
            assert_eq!(shaped(weight, symbol, BOLD).weight, bold, "{symbol}");
            assert_eq!(shaped(weight, symbol, 0).weight, weight, "{symbol}");
        }
    }
}

/// The painter asks for that face, not only the rule.
#[gpui::test]
fn issue_1035_a_bold_row_paints_cjk_regular_and_latin_bold(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Empty);
    let painter = std::rc::Rc::new(std::cell::RefCell::new(TerminalPainter::default()));
    let drawn = painter.clone();
    cx.draw(Point::default(), size(px(800.), px(600.)), |_, _| {
        canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                let bold = |symbol: &str| CellData {
                    modifier: BOLD,
                    ..cell(symbol)
                };
                let skip = CellData {
                    skip: true,
                    ..bold("")
                };
                let frame = FrameData {
                    width: 3,
                    height: 1,
                    cells: vec![bold("粗"), skip, bold("v")],
                    cursor: None,
                    hyperlinks: vec![],
                    graphics: vec![],
                };
                drawn.borrow_mut().paint_frame(
                    &frame,
                    bounds.origin,
                    None,
                    Ground::Opaque,
                    10.,
                    &font("Courier"),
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
    let mut shaped: Vec<_> = painter
        .borrow()
        .glyphs
        .iter()
        .map(|(style, symbol, _)| (symbol, style))
        .collect();
    shaped.sort_unstable();
    assert_eq!(shaped, [("v".into(), bold()), ("粗".into(), REGULAR)]);
}

#[gpui::test]
fn a_weight_only_change_discards_cached_glyphs(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Empty);
    let painter = std::rc::Rc::new(std::cell::RefCell::new(TerminalPainter::default()));
    let frame = FrameData {
        width: 2,
        height: 1,
        cells: vec![
            cell("x"),
            CellData {
                modifier: BOLD,
                ..cell("x")
            },
        ],
        cursor: None,
        hyperlinks: vec![],
        graphics: vec![],
    };
    let mut draw = |font: Font| {
        let painter = painter.clone();
        let frame = frame.clone();
        cx.draw(Point::default(), size(px(800.), px(600.)), |_, _| {
            canvas(
                |_, _, _| (),
                move |bounds, _, window, cx| {
                    let cell_width = painter.borrow_mut().cell_width(&font, window, cx);
                    painter.borrow_mut().paint_frame(
                        &frame,
                        bounds.origin,
                        None,
                        Ground::Opaque,
                        cell_width,
                        &font,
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
    };
    let cached_styles = |painter: &TerminalPainter| {
        let mut styles: Vec<usize> = painter.glyphs.iter().map(|(style, _, _)| style).collect();
        styles.sort_unstable();
        styles
    };

    let medium = terminal_font(FontWeight::MEDIUM);
    draw(medium.clone());
    assert_eq!(painter.borrow().config.as_ref(), Some(&medium));
    assert_eq!(cached_styles(&painter.borrow()), [REGULAR, bold()]);

    // Only the weight differs, and that alone must reshape both styles.
    let normal = terminal_font(FontWeight::NORMAL);
    assert_eq!(
        Font {
            weight: FontWeight::MEDIUM,
            ..normal.clone()
        },
        medium
    );
    painter.borrow_mut().configure(&normal);
    assert_eq!(
        painter.borrow().glyphs.len(),
        0,
        "a new weight discards old glyphs"
    );
    assert!(painter.borrow().cell_width.is_none(), "and the cell width");
    draw(normal.clone());
    assert_eq!(painter.borrow().config.as_ref(), Some(&normal));
    assert_eq!(cached_styles(&painter.borrow()), [REGULAR, bold()]);
}
