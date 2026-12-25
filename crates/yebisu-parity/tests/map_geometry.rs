//! Where a tab's panes go on its map, which one a tap hits, and what the map says.
use yebisu_parity::map::{
    Drawn, MAP_PANES, MapPane, MapSource, MapSpec, Mark, TabMap, pane_at, spoken, tab_map,
};
use yebisu_parity::pane_tree::{Axis, Child, Extent, Node};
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

fn tree(root: &Node, focused: usize) -> MapSource<'_> {
    MapSource::Tree {
        root,
        real: None,
        focused,
        zoomed: false,
    }
}

fn split(id: &str, axis: Axis, children: Vec<(Extent, Node)>) -> Node {
    Node::Split {
        id: id.into(),
        axis,
        children: children
            .into_iter()
            .map(|(extent, node)| Child { extent, node })
            .collect(),
    }
}

fn rect(id: &str, x: u16, y: u16, cols: u16, rows: u16) -> (String, PaneRect) {
    (id.to_owned(), PaneRect { x, y, cols, rows })
}

fn panes(map: &TabMap) -> &[MapPane] {
    match &map.drawn {
        Drawn::Panes(panes) => panes,
        _ => &[],
    }
}

/// `(x, y, w, h)` of every pane, rounded to a tenth of a point.
fn boxes(map: &TabMap) -> Vec<(f32, f32, f32, f32)> {
    let tenth = |v: f32| (v * 10.0).round() / 10.0;
    panes(map)
        .iter()
        .map(|p| (tenth(p.x), tenth(p.y), tenth(p.w), tenth(p.h)))
        .collect()
}

#[test]
fn one_pane_fills_the_map() {
    let root = Node::leaf("t1");
    let map = tab_map(&tree(&root, 0), &quiet, MapSpec::MINI);
    assert_eq!(boxes(&map), [(0.0, 0.0, 24.0, 16.0)]);
    assert!(panes(&map)[0].focused);
    assert_eq!(panes(&map)[0].number, 1);
    assert_eq!(panes(&map)[0].id, "t1");
}

#[test]
fn two_equal_panes_share_the_width_around_the_gap() {
    let root = Node::flat(&["a", "b"], false);
    let map = tab_map(&tree(&root, 1), &quiet, SHEET);
    assert_eq!(
        boxes(&map),
        [(0.0, 0.0, 100.0, 101.0), (101.0, 0.0, 100.0, 101.0)]
    );
    assert!(!panes(&map)[0].focused && panes(&map)[1].focused);
}

#[test]
fn nested_weights_keep_the_real_proportions_and_pane_order() {
    // Left third, and a right part split into an upper and a lower half.
    let right = split(
        "right",
        Axis::Column,
        vec![
            (Extent::Weight(1.0), Node::leaf("b")),
            (Extent::Weight(1.0), Node::leaf("c")),
        ],
    );
    let root = split(
        "root",
        Axis::Row,
        vec![
            (Extent::Weight(1.0), Node::leaf("a")),
            (Extent::Weight(3.0), right),
        ],
    );
    let map = tab_map(&tree(&root, 0), &quiet, SHEET);
    let ids: Vec<_> = panes(&map)
        .iter()
        .map(|p| (p.id.as_str(), p.number))
        .collect();
    assert_eq!(ids, [("a", 1), ("b", 2), ("c", 3)]);
    let drawn = boxes(&map);
    assert!((drawn[0].2 - 49.7).abs() < 0.3, "{drawn:?}");
    assert!((drawn[1].2 - 150.3).abs() < 0.3, "{drawn:?}");
    assert_eq!((drawn[1].3, drawn[2].1, drawn[2].3), (50.0, 51.0, 50.0));
}

#[test]
fn a_pane_sized_in_points_uses_the_tabs_real_size() {
    let root = split(
        "root",
        Axis::Row,
        vec![
            (Extent::Pixels(250.0), Node::leaf("a")),
            (Extent::Weight(1.0), Node::leaf("b")),
        ],
    );
    let source = MapSource::Tree {
        root: &root,
        real: Some((1000.0, 700.0)),
        focused: 0,
        zoomed: false,
    };
    let drawn = boxes(&tab_map(&source, &quiet, SHEET));
    assert!((drawn[0].2 - 49.8).abs() < 0.3, "{drawn:?}");
    // Without a real size it counts as one equal part.
    let drawn = boxes(&tab_map(&tree(&root, 0), &quiet, SHEET));
    assert!((drawn[0].2 - 100.0).abs() < 0.3, "{drawn:?}");
}

#[test]
fn panes_never_overlap_and_stay_inside_the_map() {
    let rects = [
        rect("a", 0, 0, 40, 41),
        rect("b", 41, 0, 40, 20),
        rect("c", 41, 21, 19, 20),
        rect("d", 61, 21, 20, 20),
    ];
    let source = MapSource::Rects {
        panes: &rects,
        focused: 0,
        zoomed: false,
    };
    let map = tab_map(
        &source,
        &quiet,
        MapSpec {
            gap: 3.0,
            least: 1.0,
            ..MapSpec::MINI
        },
    );
    let drawn = panes(&map);
    assert_eq!(drawn.len(), 4);
    for (i, a) in drawn.iter().enumerate() {
        assert!(a.x >= 0.0 && a.y >= 0.0 && a.x + a.w <= 24.001 && a.y + a.h <= 16.001);
        for b in &drawn[i + 1..] {
            let apart = a.x + a.w <= b.x + 0.001
                || b.x + b.w <= a.x + 0.001
                || a.y + a.h <= b.y + 0.001
                || b.y + b.h <= a.y + 0.001;
            assert!(apart, "{a:?} {b:?}");
        }
    }
}

#[test]
fn panes_too_small_to_see_become_a_count_with_the_most_urgent_mark() {
    let ids: Vec<String> = (0..9).map(|n| format!("t{n}")).collect();
    let names: Vec<&str> = ids.iter().map(String::as_str).collect();
    let root = Node::flat(&names, false);
    let mark = |id: &str| {
        if id == "t7" {
            Mark::NeedsYou
        } else {
            Mark::Done
        }
    };
    let map = tab_map(&tree(&root, 0), &mark, MapSpec::MINI);
    assert_eq!(
        map.drawn,
        Drawn::TooMany {
            count: 9,
            mark: Mark::NeedsYou
        }
    );
    assert_eq!(pane_at(&map, 1.0, 1.0), None);
    // The same tab on a sheet has room for all of them.
    assert_eq!(panes(&tab_map(&tree(&root, 0), &mark, SHEET)).len(), 9);
}

#[test]
fn a_very_large_tab_is_counted_not_laid_out() {
    let ids: Vec<String> = (0..20_000).map(|n| format!("t{n}")).collect();
    let names: Vec<&str> = ids.iter().map(String::as_str).collect();
    let root = Node::flat(&names, true);
    let huge = MapSpec {
        width: 1.0e9,
        height: 1.0e9,
        gap: 0.0,
        least: 0.0,
    };
    let map = tab_map(&tree(&root, 0), &quiet, huge);
    assert_eq!(
        map.drawn,
        Drawn::TooMany {
            count: 20_000,
            mark: Mark::Idle
        }
    );
    let more = Node::flat(&names[..MAP_PANES + 1], true);
    assert!(matches!(
        tab_map(&tree(&more, 0), &quiet, huge).drawn,
        Drawn::TooMany { count: 65, .. }
    ));
    let most = Node::flat(&names[..MAP_PANES], true);
    assert_eq!(
        panes(&tab_map(&tree(&most, 0), &quiet, huge)).len(),
        MAP_PANES
    );
}

#[test]
fn a_layout_that_is_not_known_is_never_made_up() {
    let ids = ["a".to_owned(), "b".to_owned(), "c".to_owned()];
    let mark = |id: &str| if id == "b" { Mark::Error } else { Mark::Idle };
    let map = tab_map(&MapSource::Unknown { panes: &ids }, &mark, SHEET);
    let unknown = |count, mark| Drawn::Unknown { count, mark };
    assert_eq!(map.drawn, unknown(3, Mark::Error));

    // Overlapping and empty cell rects are not a layout either.
    let overlapping = [rect("a", 0, 0, 10, 10), rect("b", 5, 5, 10, 10)];
    let narrow = [rect("a", 0, 0, 10, 10), rect("b", 10, 0, 0, 10)];
    let flat = [rect("a", 0, 0, 10, 10), rect("b", 10, 0, 10, 0)];
    for list in [&overlapping, &narrow, &flat] {
        let source = MapSource::Rects {
            panes: list,
            focused: 0,
            zoomed: false,
        };
        assert_eq!(
            tab_map(&source, &mark, SHEET).drawn,
            unknown(2, Mark::Error)
        );
    }
    let none = MapSource::Rects {
        panes: &[],
        focused: 0,
        zoomed: false,
    };
    assert_eq!(
        tab_map(&none, &mark, SHEET).drawn,
        unknown(0, Mark::NoStatus)
    );

    // A tree that names one terminal twice.
    let twice = Node::flat(&["a", "a"], false);
    assert_eq!(
        tab_map(&tree(&twice, 0), &mark, SHEET).drawn,
        unknown(2, Mark::Idle)
    );
}

#[test]
fn extreme_sizes_from_a_document_do_not_break_the_map() {
    let extents = [
        (Extent::Pixels(1.0e300), Extent::Pixels(1.0e300)),
        (Extent::Pixels(f64::MAX), Extent::Weight(f64::MIN_POSITIVE)),
        (Extent::Weight(f64::MAX), Extent::Weight(f64::MAX / 2.0)),
        (Extent::Weight(f64::NAN), Extent::Weight(1.0)),
        (Extent::Pixels(-4.0), Extent::Weight(1.0)),
    ];
    for (a, b) in extents {
        let root = split(
            "root",
            Axis::Row,
            vec![(a, Node::leaf("a")), (b, Node::leaf("b"))],
        );
        let source = MapSource::Tree {
            root: &root,
            real: Some((1000.0, 700.0)),
            focused: usize::MAX,
            zoomed: false,
        };
        let map = tab_map(&source, &quiet, SHEET);
        for pane in panes(&map) {
            assert!(pane.w.is_finite() && pane.w >= SHEET.least && !pane.focused);
        }
    }
}

#[test]
fn a_map_with_no_room_or_no_sense_shows_a_count() {
    let root = Node::flat(&["a", "b"], false);
    let bad = [
        (0.0, 16.0, 1.0),
        (f32::NAN, 16.0, 1.0),
        (24.0, f32::INFINITY, 1.0),
        (24.0, 16.0, f32::NAN),
        (24.0, 16.0, -1.0),
        (24.0, 16.0, 30.0),
    ];
    for (width, height, gap) in bad {
        let spec = MapSpec {
            width,
            height,
            gap,
            least: 3.0,
        };
        let map = tab_map(&tree(&root, 0), &quiet, spec);
        assert!(
            matches!(map.drawn, Drawn::TooMany { count: 2, .. }),
            "{spec:?}"
        );
    }
}

#[test]
fn a_tap_hits_the_pane_under_it_and_a_tap_on_a_line_the_nearest_one() {
    let root = Node::flat(&["a", "b"], false);
    let map = tab_map(&tree(&root, 0), &quiet, SHEET);
    let hit = |x, y| pane_at(&map, x, y).map(|pane| pane.id.as_str());
    assert_eq!(hit(50.0, 50.0), Some("a"));
    assert_eq!(hit(150.0, 50.0), Some("b"));
    assert_eq!(hit(100.2, 50.0), Some("a"));
    assert_eq!(hit(100.8, 50.0), Some("b"));
    assert_eq!(hit(0.0, 0.0), Some("a"));
    for (x, y) in [(-5.0, 50.0), (250.0, 50.0), (50.0, 120.0), (f32::NAN, 1.0)] {
        assert_eq!(hit(x, y), None, "{x} {y}");
    }
}

#[test]
fn the_map_says_what_it_draws() {
    let root = Node::flat(&["a", "b", "c"], false);
    let say = |marks: [Mark; 3], focused: usize, zoomed: bool| {
        let mark = move |id: &str| match id {
            "a" => marks[0],
            "b" => marks[1],
            _ => marks[2],
        };
        let source = MapSource::Tree {
            root: &root,
            real: None,
            focused,
            zoomed,
        };
        spoken(&tab_map(&source, &mark, SHEET))
    };
    let idle = Mark::Idle;
    assert_eq!(
        say([idle, idle, Mark::NeedsYou], 1, false),
        "3 panes, pane 2 current, pane 3 needs you"
    );
    assert_eq!(
        say([Mark::Done, Mark::NeedsYou, Mark::Error], 1, true),
        "3 panes, pane 2 current and zoomed, pane 2 needs you, pane 3 has an error, pane 1 is done"
    );
    assert_eq!(say([idle, idle, Mark::Working], 9, false), "3 panes");
}

#[test]
fn the_spoken_text_stays_short_and_covers_counts() {
    let ids: Vec<String> = (0..40).map(|n| format!("t{n}")).collect();
    let names: Vec<&str> = ids.iter().map(String::as_str).collect();
    let root = Node::flat(&names, false);
    let urgent = |_: &str| Mark::NeedsYou;
    let wide = MapSpec {
        width: 2000.0,
        ..SHEET
    };
    assert_eq!(
        spoken(&tab_map(&tree(&root, 0), &urgent, wide)),
        "40 panes, pane 1 current, pane 1 needs you, pane 2 needs you, pane 3 needs you, \
         pane 4 needs you, pane 5 needs you, pane 6 needs you, and 34 more"
    );
    assert_eq!(
        spoken(&tab_map(&tree(&root, 0), &urgent, MapSpec::MINI)),
        "40 panes, at least one needs you"
    );
    assert_eq!(
        spoken(&tab_map(&tree(&root, 0), &quiet, MapSpec::MINI)),
        "40 panes"
    );
    let unknown = |ids: &[String], mark: &dyn Fn(&str) -> Mark| {
        spoken(&tab_map(&MapSource::Unknown { panes: ids }, mark, SHEET))
    };
    assert_eq!(unknown(&ids[..3], &quiet), "3 panes, layout not shown");
    assert_eq!(
        unknown(&ids[..1], &urgent),
        "1 pane, layout not shown, at least one needs you"
    );
    assert_eq!(unknown(&[], &quiet), "No panes");
    let one = Node::leaf("a");
    assert_eq!(
        spoken(&tab_map(&tree(&one, 0), &urgent, SHEET)),
        "1 pane, needs you"
    );
}

#[test]
fn marks_keep_the_agents_order() {
    let mut marks = Mark::ALL;
    marks.reverse();
    marks.sort_by_key(|mark| mark.rank());
    assert_eq!(marks, Mark::ALL);
    assert_eq!(Mark::Working.or(Mark::NeedsYou), Mark::NeedsYou);
    assert_eq!(Mark::Working.or(Mark::Done), Mark::Working);
    assert_eq!(Mark::default(), Mark::Unknown);
}

#[test]
fn a_tap_beside_the_map_hits_nothing_however_wide_the_gap_is() {
    let root = Node::flat(&["a", "b"], false);
    let spec = MapSpec {
        width: 200.0,
        height: 100.0,
        gap: 8.0,
        least: 4.0,
    };
    let map = tab_map(&tree(&root, 0), &quiet, spec);
    let hit = |x, y| pane_at(&map, x, y).map(|pane| pane.id.as_str());
    for (x, y) in [(-1.0, 50.0), (201.0, 50.0), (50.0, -1.0), (50.0, 101.0)] {
        assert_eq!(hit(x, y), None, "{x} {y}");
    }
    // The edges and the whole gap belong to the map.
    assert_eq!((hit(0.0, 100.0), hit(200.0, 0.0)), (Some("a"), Some("b")));
    assert_eq!((hit(99.0, 50.0), hit(101.0, 50.0)), (Some("a"), Some("b")));
}

#[test]
fn panes_that_all_have_a_size_in_points_share_the_tab_by_size() {
    let root = split(
        "root",
        Axis::Row,
        vec![
            (Extent::Pixels(240.0), Node::leaf("side")),
            (Extent::Pixels(720.0), Node::leaf("main")),
        ],
    );
    for real in [None, Some((960.0, 600.0)), Some((400.0, 300.0))] {
        let source = MapSource::Tree {
            root: &root,
            real,
            focused: 0,
            zoomed: false,
        };
        let drawn = boxes(&tab_map(&source, &quiet, SHEET));
        assert!((drawn[0].2 - 49.75).abs() < 0.3, "{real:?} {drawn:?}");
    }
    // The same below another split.
    let under = split(
        "column",
        Axis::Column,
        vec![
            (Extent::Weight(1.0), Node::leaf("top")),
            (Extent::Weight(1.0), root),
        ],
    );
    let drawn = boxes(&tab_map(&tree(&under, 0), &quiet, SHEET));
    assert!((drawn[1].2 - 49.75).abs() < 0.3, "{drawn:?}");
}

#[test]
fn stacked_panes_too_low_to_see_become_a_count() {
    let ids = ["a", "b", "c", "d", "e"];
    let four = Node::flat(&ids[..4], true);
    let five = Node::flat(&ids, true);
    assert_eq!(
        panes(&tab_map(&tree(&four, 0), &quiet, MapSpec::MINI)).len(),
        4
    );
    assert!(matches!(
        tab_map(&tree(&five, 0), &quiet, MapSpec::MINI).drawn,
        Drawn::TooMany { count: 5, .. }
    ));
}

#[test]
fn sizes_in_points_that_make_no_sense_count_as_equal_parts() {
    let row = |points: f64| {
        let ids = ["a", "b", "c"];
        let extents = [
            Extent::Pixels(points),
            Extent::Pixels(points),
            Extent::Weight(1.0),
        ];
        let children = extents
            .into_iter()
            .zip(ids)
            .map(|(extent, id)| (extent, Node::leaf(id)));
        split("root", Axis::Row, children.collect())
    };
    for (points, real) in [
        (1.0e30, (1000.0, 700.0)),
        (100.0, (0.5, 0.5)),
        (100.0, (f32::NAN, 700.0)),
    ] {
        let root = row(points);
        let source = MapSource::Tree {
            root: &root,
            real: Some(real),
            focused: 0,
            zoomed: false,
        };
        let drawn = boxes(&tab_map(&source, &quiet, SHEET));
        assert_eq!(drawn.len(), 3, "{points} {real:?}");
        assert!(
            drawn.iter().all(|pane| (pane.2 - 66.3).abs() < 0.5),
            "{drawn:?}"
        );
    }
}

#[test]
fn six_marks_are_all_named_with_nothing_more() {
    let root = Node::flat(&["a", "b", "c", "d", "e", "f"], false);
    let text = spoken(&tab_map(&tree(&root, 0), &|_| Mark::Error, SHEET));
    assert!(text.ends_with("pane 6 has an error"), "{text}");
}
