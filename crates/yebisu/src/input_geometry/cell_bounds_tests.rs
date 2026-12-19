//! `cell_bounds` draws a cell where `cell_at` finds it: on the grid, in a
//! pane of a split, in a popup and in a pane drawn between rows. The edit
//! bar is placed next to a selection by it (`shell/edit_bar_place.rs`).
use super::*;
use crate::mock_peer;
use sheprd_client::protocol::ClientShellPopupSurface;

const CELL_WIDTH: f32 = 8.4;
const CELL_HEIGHT: f32 = 20.;

fn geometry() -> InputGeometry {
    InputGeometry::from_canvas(
        Bounds::new(point(px(301.), px(69.)), size(px(900.), px(700.))),
        CELL_WIDTH,
        CELL_HEIGHT,
    )
}

/// Each cell is one cell in size, and a press at its middle hits it.
fn round_trip(geometry: &InputGeometry, surface: &PaneSurfaceFrame, cells: &[(u16, u16)]) {
    for &cell in cells {
        let bounds = geometry
            .cell_bounds(surface, cell)
            .unwrap_or_else(|| panic!("{cell:?} is not drawn"));
        assert_eq!(
            bounds.size,
            size(px(CELL_WIDTH), px(CELL_HEIGHT)),
            "{cell:?}"
        );
        assert_eq!(
            geometry.cell_at(surface, bounds.center(), None),
            Some(cell),
            "{cell:?} drawn at {bounds:?}"
        );
    }
}

#[test]
fn a_grid_cell_is_drawn_where_a_press_hits_it() {
    let geometry = geometry();
    let surface = mock_peer::surface(1);
    round_trip(&geometry, &surface, &[(0, 0), (5, 7), (12, 7), (79, 23)]);
    let first = geometry.cell_bounds(&surface, (0, 0));
    assert_eq!(first.map(|b| b.origin), Some(geometry.grid.origin));
    assert_eq!(
        geometry.cell_bounds(&surface, (80, 0)),
        None,
        "past the frame"
    );
}

#[test]
fn a_split_pane_cell_is_drawn_in_its_own_pane() {
    let geometry = geometry();
    let mut surface = mock_peer::surface(1);
    surface.frame.width = 40;
    surface.frame.height = 12;
    surface.panes = mock_peer::split::panes(40, 12, [true, true], false);
    assert_eq!(geometry.framed_panes(&surface).len(), 2, "fixture: a split");
    round_trip(
        &geometry,
        &surface,
        &[(1, 1), (18, 10), (21, 1), (38, 10), (25, 6)],
    );
    // Column 19 is the left pane's border: no pane's cells hold it.
    assert_eq!(geometry.cell_bounds(&surface, (19, 5)), None);
}

#[test]
fn a_popup_cell_is_drawn_in_the_popup() {
    let geometry = geometry();
    let mut surface = mock_peer::surface(1);
    let mut frame = surface.frame.clone();
    frame.width = 20;
    frame.height = 6;
    surface.popup = Some(Box::new(ClientShellPopupSurface {
        terminal_id: "popup".into(),
        title: String::new(),
        width: None,
        height: None,
        frame,
        mouse_reporting: false,
        sgr_pixel_mouse: false,
        pixel_width: 0,
        pixel_height: 0,
    }));
    round_trip(&geometry, &surface, &[(0, 0), (7, 3), (19, 5)]);
    assert_eq!(
        geometry.cell_bounds(&surface, (20, 0)),
        None,
        "past the popup"
    );
}

#[test]
fn a_pane_drawn_between_rows_is_drawn_where_it_slid() {
    let mut geometry = geometry();
    let surface = mock_peer::surface(1);
    let still = geometry.cell_bounds(&surface, (3, 4));
    geometry.slide = Some((
        SurfaceRect {
            x: 0,
            y: 0,
            width: 80,
            height: 24,
        },
        0.5,
    ));
    round_trip(&geometry, &surface, &[(3, 4), (0, 0), (79, 23)]);
    assert_eq!(
        geometry.cell_bounds(&surface, (3, 4)).map(|b| b.origin.y),
        still.map(|b| b.origin.y + px(CELL_HEIGHT / 2.)),
        "half a row below its grid position"
    );
}
