//! A fresh prompt on row 0 shows without a key press.
use super::*;
use sheprd_client::protocol::CursorState;

/// The pane's name chip hangs over its outline; the first text row starts
/// just under it, whichever pane has the focus.
#[gpui::test]
fn issue_1105_the_name_chip_leaves_a_fresh_prompt_in_sight(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Empty);
    for focused in [0, 1] {
        let mut surface = split_surface();
        let width = usize::from(surface.frame.width);
        for (index, pane) in surface.panes.iter_mut().enumerate() {
            pane.focused = index == focused;
            let start = usize::from(pane.inner_rect.x);
            surface.frame.cells[start].symbol = "%".into();
            surface.frame.cells[start + 1].symbol = " ".into();
        }
        assert!(surface.frame.cells.len() > width);
        surface.frame.cursor = Some(CursorState {
            x: surface.panes[focused].inner_rect.x + 2,
            y: 0,
            visible: true,
            shape: 1,
        });
        let geometry = InputGeometry::from_canvas(
            Bounds::new(point(px(0.), px(0.)), size(px(800.), px(500.))),
            10.,
            20.,
        );
        let rows: Vec<_> = geometry
            .framed_panes(&surface)
            .iter()
            .map(|pane| (pane.outline, pane.body))
            .collect();
        assert_eq!(rows.len(), 2);
        let canvas_bounds = geometry.canvas_bounds();
        let chips = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let painted = chips.clone();
        cx.draw(canvas_bounds.origin, canvas_bounds.size, |_, _| {
            canvas(
                |_, _, _| (),
                move |_, _, window, cx| {
                    let mut painter = crate::terminal_painter::TerminalPainter::default();
                    let assets = sheprd_client::SurfaceImages::default();
                    for placement in geometry.framed_panes(&surface) {
                        painted.borrow_mut().push(painter.paint_framed_pane(
                            &surface,
                            placement,
                            "zsh",
                            crate::shell::rename::labels::ChipLook::default(),
                            10.,
                            &font("Menlo"),
                            &[],
                            (&assets, &[]),
                            None,
                            0.,
                            window,
                            cx,
                        ));
                    }
                },
            )
            .size_full()
        });
        for (chip, (_, body)) in chips.borrow().iter().zip(&rows) {
            assert!(
                chip.bottom() <= body.top(),
                "the chip {chip:?} covers the first row of {body:?}"
            );
        }
        // Whatever else reaches row 0 is the pane's own outline, which is
        // painted first, or a cell inside its body.
        cx.update(|window, _| {
            let scale = window.scale_factor();
            let edge = 1.;
            let near = |a: Bounds<gpui::ScaledPixels>, b: Bounds<gpui::ScaledPixels>| {
                (a.left() - b.left()).0.abs() <= edge
                    && (a.top() - b.top()).0.abs() <= edge
                    && (a.right() - b.right()).0.abs() <= edge
                    && (a.bottom() - b.bottom()).0.abs() <= edge
            };
            let quads = window.painted_quads();
            for (outline, body) in &rows {
                let first = Bounds::new(body.origin, size(body.size.width, px(20.))).scale(scale);
                let mut cells = 0;
                for quad in quads.iter().filter(|quad| quad.bounds.intersects(&first)) {
                    if near(quad.bounds, outline.scale(scale)) {
                        assert_eq!(cells, 0, "the outline is under the text");
                        continue;
                    }
                    cells += 1;
                    assert!(
                        quad.bounds.top().0 >= first.top().0 - edge,
                        "{:?} lies over the first row {first:?}",
                        quad.bounds
                    );
                }
                assert!(cells > 0, "the first row is drawn");
            }
        });
    }
}
