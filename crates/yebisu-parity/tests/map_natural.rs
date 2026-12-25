//! A tab drawn with its panes at the sizes another screen gave them.
use yebisu_parity::pane_tree::{Axis, Child, Extent, NATURAL_CELLS, Node, layout, natural};
use yebisu_parity::rect::PaneRect;

fn split(axis: Axis, id: &str, nodes: Vec<Node>) -> Node {
    Node::Split {
        id: id.into(),
        axis,
        children: nodes
            .into_iter()
            .map(|node| Child {
                extent: Extent::Weight(1.0),
                node,
            })
            .collect(),
    }
}

/// `a` beside `b` over `c`.
fn nested() -> Node {
    split(
        Axis::Row,
        "row",
        vec![
            Node::leaf("a"),
            split(
                Axis::Column,
                "column",
                vec![Node::leaf("b"), Node::leaf("c")],
            ),
        ],
    )
}

fn rect(x: u16, y: u16, cols: u16, rows: u16) -> PaneRect {
    PaneRect { x, y, cols, rows }
}

#[test]
fn one_pane_is_the_whole_frame_at_its_size() {
    let made = natural(&Node::leaf("a"), &[(197, 53)]).unwrap_or_else(|| panic!("one pane"));
    assert_eq!((made.cols, made.rows), (197, 53));
    assert_eq!(made.layout.rects, [rect(0, 0, 197, 53)]);
    assert!(made.layout.dividers.is_empty() && made.layout.fits);
}

#[test]
fn every_pane_keeps_its_size_beside_and_below_the_others() {
    let made = natural(&nested(), &[(100, 53), (96, 26), (96, 26)])
        .unwrap_or_else(|| panic!("three panes"));
    assert_eq!((made.cols, made.rows), (197, 53));
    assert_eq!(
        made.layout.rects,
        [
            rect(0, 0, 100, 53),
            rect(101, 0, 96, 26),
            rect(101, 27, 96, 26)
        ]
    );
    let lines = &made.layout.dividers;
    let mut found: Vec<_> = lines
        .iter()
        .map(|line| (line.axis, line.at, line.from, line.len))
        .collect();
    found.sort_by_key(|line| line.1);
    assert_eq!(
        found,
        [(Axis::Column, 26, 101, 96), (Axis::Row, 100, 0, 53)]
    );
}

/// Sizes that come from one frame give that frame's own layout back, with
/// the same lines, so a line can be moved in either.
#[test]
fn the_sizes_of_a_layout_give_the_same_layout() {
    let tree = split(
        Axis::Column,
        "root",
        vec![nested(), Node::leaf("d"), Node::leaf("e")],
    );
    let laid = layout(&tree, 161, 50, None);
    let sizes: Vec<_> = laid
        .rects
        .iter()
        .map(|rect| (rect.cols, rect.rows))
        .collect();
    let made = natural(&tree, &sizes).unwrap_or_else(|| panic!("sizes of a layout"));
    assert_eq!(made.layout.rects, laid.rects);
    let sorted = |mut lines: Vec<yebisu_parity::pane_tree::Divider>| {
        lines.sort_by_key(|line| (line.path.clone(), line.index));
        lines
    };
    assert_eq!(sorted(made.layout.dividers), sorted(laid.dividers));
}

#[test]
fn a_smaller_pane_leaves_its_place_blank_and_overlaps_nothing() {
    let made = natural(&nested(), &[(80, 24), (120, 40), (30, 10)])
        .unwrap_or_else(|| panic!("unequal sizes"));
    assert_eq!((made.cols, made.rows), (201, 51));
    assert_eq!(made.layout.rects[2], rect(81, 41, 30, 10));
}

/// Sizes are host text: none may make a huge or broken frame.
#[test]
fn sizes_that_cannot_be_a_tab_give_nothing() {
    assert!(natural(&nested(), &[(80, 24), (80, 24)]).is_none());
    assert!(natural(&nested(), &[(80, 24), (0, 24), (80, 24)]).is_none());
    assert!(natural(&Node::leaf("a"), &[(NATURAL_CELLS + 1, 24)]).is_none());
    assert!(natural(&nested(), &[(NATURAL_CELLS, 24), (80, 24), (80, 24)]).is_none());
    assert!(natural(&nested(), &[(u16::MAX, u16::MAX); 3]).is_none());
}
