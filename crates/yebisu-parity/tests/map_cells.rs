//! The map of a Herdr 1 tab, from the cells the daemon sent.
use yebisu_parity::map::{Drawn, MapSource, MapSpec, Mark, TabMap, pane_at, tab_map};
use yebisu_parity::rect::PaneRect;

const SHEET: MapSpec = MapSpec {
    width: 201.0,
    height: 101.0,
    gap: 1.0,
    least: 4.0,
};

fn quiet(_: &str) -> Mark {
    Mark::Idle
}

fn rect(id: &str, x: u16, y: u16, cols: u16, rows: u16) -> (String, PaneRect) {
    (id.to_owned(), PaneRect { x, y, cols, rows })
}

/// `(x, y, w, h)` of every pane, rounded to a tenth of a point.
fn boxes(map: &TabMap) -> Vec<(f32, f32, f32, f32)> {
    let tenth = |v: f32| (v * 10.0).round() / 10.0;
    let Drawn::Panes(panes) = &map.drawn else {
        return Vec::new();
    };
    panes
        .iter()
        .map(|p| (tenth(p.x), tenth(p.y), tenth(p.w), tenth(p.h)))
        .collect()
}

/// The map of cell rects with the first pane focused.
fn cells(panes: &[(String, PaneRect)], spec: MapSpec) -> TabMap {
    let source = MapSource::Rects {
        panes,
        focused: 0,
        zoomed: false,
    };
    tab_map(&source, &quiet, spec)
}

#[test]
fn cell_rects_with_and_without_a_line_between_them_get_the_same_gap() {
    let lined = [rect("a", 0, 1, 100, 50), rect("b", 101, 1, 100, 50)];
    let joined = [rect("a", 0, 0, 100, 50), rect("b", 100, 0, 100, 50)];
    for list in [&lined, &joined] {
        let source = MapSource::Rects {
            panes: list,
            focused: 0,
            zoomed: false,
        };
        let map = tab_map(&source, &quiet, SHEET);
        assert_eq!(
            boxes(&map),
            [(0.0, 0.0, 100.0, 101.0), (101.0, 0.0, 100.0, 101.0)]
        );
    }
}

#[test]
fn a_tap_in_a_hole_of_the_layout_hits_nothing() {
    let rects = [rect("a", 0, 0, 50, 50), rect("b", 0, 51, 101, 50)];
    let source = MapSource::Rects {
        panes: &rects,
        focused: 0,
        zoomed: false,
    };
    let map = tab_map(&source, &quiet, SHEET);
    assert_eq!(pane_at(&map, 180.0, 10.0), None);
    assert_eq!(pane_at(&map, 180.0, 90.0).map(|pane| pane.number), Some(2));
}

#[test]
fn a_pane_id_sent_twice_or_empty_is_not_a_layout() {
    // A tap on either pane would go to the first one.
    let twice = [rect("p1", 0, 0, 40, 24), rect("p1", 41, 0, 39, 24)];
    let empty = [rect("p1", 0, 0, 40, 24), rect("", 41, 0, 39, 24)];
    for list in [&twice, &empty] {
        let source = MapSource::Rects {
            panes: list,
            focused: 0,
            zoomed: false,
        };
        let map = tab_map(&source, &quiet, SHEET);
        assert!(
            matches!(map.drawn, Drawn::Unknown { count: 2, .. }),
            "{map:?}"
        );
    }
}

#[test]
fn cells_that_start_away_from_the_corner_fill_the_whole_map() {
    let map = cells(&[rect("a", 30, 7, 50, 20), rect("b", 80, 7, 50, 20)], SHEET);
    assert_eq!(
        boxes(&map),
        [(0.0, 0.0, 100.0, 101.0), (101.0, 0.0, 100.0, 101.0)]
    );
}

#[test]
fn cells_at_the_end_of_the_number_range_keep_their_share() {
    let map = cells(
        &[rect("a", 0, 0, 60_000, 9), rect("b", 60_000, 0, 20_000, 9)],
        SHEET,
    );
    let drawn = boxes(&map);
    assert!((drawn[0].2 - 150.25).abs() < 0.1, "{drawn:?}");
}

#[test]
fn space_between_panes_that_is_wider_than_the_gap_stays() {
    let spec = MapSpec {
        width: 100.0,
        ..SHEET
    };
    let map = cells(&[rect("a", 0, 0, 40, 9), rect("b", 60, 0, 40, 9)], spec);
    assert_eq!(
        boxes(&map),
        [(0.0, 0.0, 40.0, 101.0), (60.0, 0.0, 40.0, 101.0)]
    );
    assert_eq!(pane_at(&map, 50.0, 50.0), None);
}

#[test]
fn a_tap_on_the_line_of_cells_between_two_panes_hits_one_of_them() {
    let spec = MapSpec {
        width: 105.0,
        height: 105.0,
        gap: 0.0,
        least: 1.0,
    };
    // Each cell is five points wide, or high.
    let beside = [rect("a", 0, 0, 10, 9), rect("b", 11, 0, 10, 9)];
    let above = [rect("a", 0, 0, 100, 10), rect("b", 0, 11, 100, 10)];
    let hit = |panes: &[(String, PaneRect)], x, y| pane_at(&cells(panes, spec), x, y).cloned();
    assert_eq!(hit(&beside, 51.0, 50.0).map(|pane| pane.number), Some(1));
    assert_eq!(hit(&beside, 54.0, 50.0).map(|pane| pane.number), Some(2));
    assert_eq!(hit(&above, 50.0, 51.0).map(|pane| pane.number), Some(1));
    assert_eq!(hit(&above, 50.0, 54.0).map(|pane| pane.number), Some(2));
}

#[test]
fn a_pane_of_just_the_least_size_is_drawn() {
    let spec = MapSpec {
        width: 8.0,
        height: 8.0,
        gap: 1.0,
        least: 8.0,
    };
    let map = cells(&[rect("a", 0, 0, 8, 8)], spec);
    assert_eq!(boxes(&map), [(0.0, 0.0, 8.0, 8.0)]);
}
