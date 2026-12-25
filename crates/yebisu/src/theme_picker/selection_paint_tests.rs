//! What a selection paints (yebisu, Herdr issue 357). Underlines are drawn in
//! their text's colour, so the painted quads show which colour text got.
use super::*;

fn drawn(theme: Theme, tint: Option<Tint>, cx: &mut TestAppContext) -> Vec<Background> {
    const UNDERLINED: u16 = 1 << 3;
    let (_, cx) = cx.add_window_view(|_, _| Empty);
    cx.draw(Point::default(), size(px(100.), px(40.)), move |_, _| {
        canvas(
            |_, _, _| (),
            move |_, _, window, cx| {
                // Palette 8, a comment, in both cells; only the second is selected.
                let comment = CellData {
                    fg: 0x0100_0008,
                    modifier: UNDERLINED,
                    ..cell("a")
                };
                let frame = FrameData {
                    width: 2,
                    height: 1,
                    cells: vec![comment; 2],
                    cursor: None,
                    hyperlinks: vec![],
                    graphics: vec![],
                };
                let highlights: Vec<_> = tint
                    .map(|tint| Highlight {
                        row: 0,
                        columns: 1..2,
                        tint,
                    })
                    .into_iter()
                    .collect();
                let mut painter = TerminalPainter::default();
                painter.set_appearance(14., 20., theme.clone());
                painter.paint_frame(
                    &frame,
                    point(px(0.), px(0.)),
                    None,
                    Ground::Opaque,
                    10.,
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
    cx.update(|window, _| {
        window
            .painted_quads()
            .iter()
            .map(|quad| quad.background)
            .collect()
    })
}

fn count(quads: &[Background], colour: u32) -> usize {
    let wanted: Background = rgb(colour).into();
    quads.iter().filter(|quad| **quad == wanted).count()
}

#[gpui::test]
fn only_highlighted_dark_text_changes_its_colour(cx: &mut TestAppContext) {
    let theme = Theme::default();
    let comment = CellData {
        fg: 0x0100_0008,
        ..cell("a")
    };
    let comment = cell_colors(&comment, &theme).0;
    assert_eq!(count(&drawn(theme.clone(), None, cx), comment), 2);
    // A search match hides the comment's grey as a selection does.
    for tint in [Tint::Match, Tint::Selection] {
        let quads = drawn(theme.clone(), Some(tint), cx);
        assert_eq!(count(&quads, comment), 1, "{tint:?}");
        assert_eq!(count(&quads, theme.foreground), 1, "{tint:?}");
    }
}

#[gpui::test]
fn a_themes_selection_colours_are_painted(cx: &mut TestAppContext) {
    let mut theme = Theme::default();
    theme.selected.background = Some(0x445566);
    theme.selected.foreground = Some(0xfedcba);
    let quads = drawn(theme, Some(Tint::Selection), cx);
    assert_eq!(count(&quads, 0x445566), 1);
    assert_eq!(count(&quads, 0xfedcba), 1);
}
