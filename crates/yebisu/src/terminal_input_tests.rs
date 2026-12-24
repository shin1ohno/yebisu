//! The place a composition and its candidate window are drawn at.
use crate::{input_geometry::InputGeometry, mock_peer, terminal_painter::TerminalPainter};
use gpui::{Bounds, Empty, Point, TestAppContext, canvas, font, point, prelude::*, px, size};
use sheprd_client::protocol::*;

#[gpui::test]
fn mid_clause_rotation_keyboard_resize_share_paint_hit_and_candidate_geometry(
    cx: &mut TestAppContext,
) {
    let (_, cx) = cx.add_window_view(|_, _| Empty);
    cx.draw(Point::default(), size(px(900.), px(900.)), |_, _| {
        canvas(
            |_, _, _| (),
            |_, _, window, cx| {
                let mut painter = TerminalPainter::default();
                let font = font("Menlo");
                let cell_width = painter.cell_width(&font, window, cx);
                let (text, selected) = ("kanakana", 2..4);
                for (width, height) in [(120., 300.), (260., 140.), (120., 100.)] {
                    let geometry = InputGeometry {
                        grid: Bounds::new(point(px(20.), px(80.)), size(px(width), px(height))),
                        cell_width,
                        cell_height: 20.,
                        slide: None,
                    };
                    let mut surface = mock_peer::surface(7);
                    let col = (width / cell_width).floor() as u16 - 1;
                    let row = (height / 20.).floor() as u16 - 1;
                    surface.frame.cursor = Some(CursorState {
                        x: col,
                        y: row,
                        visible: true,
                        shape: 1,
                    });
                    let cursor = geometry.cursor(Some(&surface));
                    let area = geometry.area(Some(&surface));
                    painter.paint_composition(text, cursor.origin, area, &font, window);
                    let clause = painter.composition_bounds(
                        text,
                        selected.clone(),
                        cursor,
                        area,
                        &font,
                        window,
                    );
                    let end = painter.composition_bounds(text, 8..8, cursor, area, &font, window);
                    assert!(
                        clause.left() < cursor.left(),
                        "candidate must follow mid-clause, not cursor cell"
                    );
                    assert!(
                        clause.left() < end.left(),
                        "candidate must not jump to composition end"
                    );
                    assert_eq!(
                        painter.composition_index(text, clause.origin, cursor, area, &font, window),
                        Some(2),
                        "paint and hit-test differ"
                    );
                    assert!(geometry.contains(clause.origin));
                    assert_eq!(
                        clause.top(),
                        px(80. + f32::from(row) * 20.),
                        "rotation/keyboard resize must move candidate with painted row"
                    );
                    assert_eq!(
                        end.right(),
                        geometry.grid.right(),
                        "rotation/keyboard resize must use the new right edge"
                    );
                }
            },
        )
        .size_full()
    });
}

#[test]
fn popup_paint_and_candidate_use_the_same_center_and_cursor() {
    let mut surface = mock_peer::surface(7);
    let mut popup = surface.frame.clone();
    popup.width = 20;
    popup.height = 6;
    popup.cursor = Some(CursorState {
        x: 2,
        y: 3,
        visible: true,
        shape: 1,
    });
    surface.popup = Some(Box::new(ClientShellPopupSurface {
        terminal_id: "popup".into(),
        title: "test".into(),
        width: None,
        height: None,
        frame: popup,
        mouse_reporting: false,
        sgr_pixel_mouse: false,
        pixel_width: 0,
        pixel_height: 0,
    }));
    let geometry = InputGeometry {
        grid: Bounds::new(point(px(20.), px(80.)), size(px(800.), px(480.))),
        cell_width: 10.,
        cell_height: 20.,
        slide: None,
    };
    let area = geometry.area(Some(&surface));
    assert_eq!(
        area,
        Bounds::new(point(px(320.), px(260.)), size(px(200.), px(120.)))
    );
    assert_eq!(
        geometry.cursor(Some(&surface)),
        Bounds::new(point(px(340.), px(320.)), size(px(10.), px(20.)))
    );
}
