use crate::core::pane_tree::{Axis, Extent, Node};
use crate::shell::herdr2_frame::panes::{PaneRect, pane_rects};
use yebisu_parity::pane_tree::{Direction, across, drag, layout, neighbour, step};

fn rect(x: u16, y: u16, cols: u16, rows: u16) -> PaneRect {
    PaneRect { x, y, cols, rows }
}

/// `[ a | b ]` with `b` split down into `b / c`, and `c` split right into
/// `c | d`: three levels, both axes.
fn nested() -> Node {
    let mut tree = Node::flat(&["a", "b"], false);
    assert!(tree.split("b", "c", ("pc".into(), "s1".into()), Axis::Column));
    assert!(tree.split("c", "d", ("pd".into(), "s2".into()), Axis::Row));
    tree
}

fn no_overlap(rects: &[PaneRect]) -> bool {
    rects.iter().enumerate().all(|(i, a)| {
        rects.iter().skip(i + 1).all(|b| {
            a.x + a.cols <= b.x || b.x + b.cols <= a.x || a.y + a.rows <= b.y || b.y + b.rows <= a.y
        })
    })
}

#[test]
fn flat_equal_layouts_match_the_two_pane_golden_arithmetic() {
    for (cols, rows) in [(80, 24), (81, 25), (3, 3), (2, 2), (1, 1), (200, 60)] {
        for count in 1..=5 {
            for vertical in [false, true] {
                let names: Vec<String> = (0..count).map(|i| i.to_string()).collect();
                let names: Vec<&str> = names.iter().map(String::as_str).collect();
                let tree = Node::flat(&names, vertical);
                let laid = layout(&tree, cols, rows, None);
                let golden = pane_rects(cols, rows, count, vertical);
                if golden.len() == count {
                    assert!(laid.fits, "{cols}x{rows} {count} {vertical}");
                    assert_eq!(laid.rects, golden, "{cols}x{rows} {count} {vertical}");
                } else {
                    assert!(!laid.fits || count == 1, "{cols}x{rows} {count} {vertical}");
                }
            }
        }
    }
}

#[test]
fn nested_mixed_axes_get_their_own_rects_and_lines() {
    let laid = layout(&nested(), 81, 25, None);
    assert!(laid.fits);
    assert_eq!(
        laid.rects,
        vec![
            rect(0, 0, 40, 25),
            rect(41, 0, 40, 12),
            rect(41, 13, 19, 12),
            rect(61, 13, 19, 12),
        ]
    );
    assert!(no_overlap(&laid.rects));
    let lines: Vec<_> = laid
        .dividers
        .iter()
        .map(|d| (d.path.clone(), d.index, d.axis, d.at, d.from, d.len))
        .collect();
    assert_eq!(
        lines,
        vec![
            (vec![], 0, Axis::Row, 40, 0, 25),
            (vec![1], 0, Axis::Column, 12, 41, 40),
            (vec![1, 1], 0, Axis::Row, 60, 13, 12),
        ]
    );
    assert_eq!(laid.dividers[0].before, 0..1);
    assert_eq!(laid.dividers[0].after, 1..4);
    assert_eq!(across(&nested()), (3, 2));
}

#[test]
fn many_panes_stay_inside_the_frame_and_never_overlap() {
    for count in [17_usize, 64] {
        let mut tree = Node::leaf("0");
        for i in 1..count {
            let axis = if i % 2 == 0 { Axis::Row } else { Axis::Column };
            let target = (i / 2).to_string();
            assert!(tree.split(
                &target,
                &i.to_string(),
                (format!("p{i}"), format!("s{i}")),
                axis
            ));
        }
        let laid = layout(&tree, 400, 200, None);
        assert!(laid.fits, "{count}");
        assert_eq!(laid.rects.len(), count);
        assert!(no_overlap(&laid.rects));
        assert!(
            laid.rects
                .iter()
                .all(|r| r.cols > 0 && r.rows > 0 && r.x + r.cols <= 400 && r.y + r.rows <= 200)
        );
        // Too small a frame shows one pane instead of empty ones.
        let tiny = layout(&tree, 6, 4, None);
        assert!(!tiny.fits);
        assert_eq!(tiny.rects, vec![rect(0, 0, 6, 4); count]);
    }
}

#[test]
fn weights_and_points_divide_the_span() {
    let mut tree = Node::flat(&["a", "b", "c"], false);
    assert!(tree.set_weights(&[], &[2.0, 1.0, 1.0]));
    let laid = layout(&tree, 82, 10, None);
    assert_eq!(
        laid.rects.iter().map(|r| r.cols).collect::<Vec<_>>(),
        vec![40, 20, 20]
    );
    if let Node::Split { children, .. } = &mut tree {
        children[0].extent = Extent::Pixels(100.0);
    }
    // 100 pt at 10 pt a cell: 10 columns; the rest share by weight.
    let laid = layout(&tree, 82, 10, Some((10.0, 20.0)));
    assert_eq!(
        laid.rects.iter().map(|r| r.cols).collect::<Vec<_>>(),
        vec![10, 35, 35]
    );
}

#[test]
fn neighbours_prefer_panes_beside_then_distance_then_order() {
    let laid = layout(&nested(), 81, 25, None);
    let rects = &laid.rects;
    assert_eq!(neighbour(rects, 0, Direction::Right), Some(1));
    assert_eq!(neighbour(rects, 0, Direction::Left), None);
    assert_eq!(neighbour(rects, 1, Direction::Down), Some(2));
    assert_eq!(neighbour(rects, 2, Direction::Right), Some(3));
    assert_eq!(neighbour(rects, 3, Direction::Left), Some(2));
    assert_eq!(neighbour(rects, 3, Direction::Up), Some(1));
    assert_eq!(neighbour(rects, 2, Direction::Left), Some(0));
    assert_eq!(neighbour(rects, 1, Direction::Up), None);
}

#[test]
fn steps_and_drags_move_one_line_and_keep_the_minimum() {
    let tree = nested();
    let laid = layout(&tree, 81, 25, None);
    // Pane 0 grows to the right: the root line moves.
    let (path, weights) =
        step(&tree, &laid, 0, Direction::Right, 4, 2).unwrap_or_else(|| panic!("line"));
    assert_eq!(path, Vec::<usize>::new());
    assert_eq!(weights, vec![44.0, 36.0]);
    // Pane 3 has no line on its right: its left edge moves right instead.
    let (path, weights) =
        step(&tree, &laid, 3, Direction::Right, 3, 2).unwrap_or_else(|| panic!("line"));
    assert_eq!(path, vec![1, 1]);
    assert_eq!(weights, vec![22.0, 16.0]);
    // Up from pane 2 moves the line between b and the c|d row.
    let (path, weights) =
        step(&tree, &laid, 2, Direction::Up, 2, 2).unwrap_or_else(|| panic!("line"));
    assert_eq!(path, vec![1]);
    assert_eq!(weights, vec![10.0, 14.0]);
    // A pane with no line along that axis cannot step.
    assert!(
        step(
            &Node::flat(&["a", "b"], false),
            &layout(&Node::flat(&["a", "b"], false), 81, 25, None),
            0,
            Direction::Up,
            1,
            1
        )
        .is_none()
    );
    // A drag past the far pane keeps it at the minimum.
    let root = &laid.dividers[0];
    assert_eq!(drag(&tree, &laid, root, 200, 10), Some(vec![70.0, 10.0]));
    assert_eq!(drag(&tree, &laid, root, 0, 10), Some(vec![10.0, 70.0]));
    let mut moved = tree.clone();
    assert!(moved.set_weights(&[], &[70.0, 10.0]));
    let again = layout(&moved, 81, 25, None);
    assert_eq!(again.rects[0].cols, 70);
    assert_eq!(again.dividers[0].at, 70);
}

/// herdr-app #279: leaving a column split in two and coming back lands on
/// its first pane, not on the one split last or the taller one.
#[test]
fn issue_279_moving_back_into_a_split_column_lands_on_its_first_pane() {
    let column = [rect(0, 0, 40, 12), rect(0, 13, 40, 13), rect(41, 0, 40, 26)];
    assert_eq!(neighbour(&column, 2, Direction::Left), Some(0));
    assert_eq!(neighbour(&column, 0, Direction::Right), Some(2));
    assert_eq!(neighbour(&column, 1, Direction::Right), Some(2));
    // The same on the right side of the tab, and turned: two panes over one.
    let right = [
        rect(0, 0, 40, 26),
        rect(41, 0, 40, 12),
        rect(41, 13, 40, 13),
    ];
    assert_eq!(neighbour(&right, 0, Direction::Right), Some(1));
    let over = [rect(0, 0, 40, 12), rect(41, 0, 41, 12), rect(0, 13, 82, 13)];
    assert_eq!(neighbour(&over, 2, Direction::Up), Some(0));
    let under = [
        rect(0, 0, 82, 13),
        rect(0, 14, 40, 12),
        rect(41, 14, 41, 12),
    ];
    assert_eq!(neighbour(&under, 0, Direction::Down), Some(1));
}
