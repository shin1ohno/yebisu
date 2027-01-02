//! Sizes in a shared document come from other apps: no size may stop the app.
use yebisu_parity::pane_tree::{Axis, Child, Extent, Node, layout};

fn row(extents: &[Extent]) -> Node {
    let child = |(index, extent): (usize, &Extent)| Child {
        extent: *extent,
        node: Node::leaf(&format!("t{index}")),
    };
    Node::Split {
        id: "root".into(),
        axis: Axis::Row,
        children: extents.iter().enumerate().map(child).collect(),
    }
}

fn cols(extents: &[Extent]) -> Vec<u16> {
    let laid = layout(&row(extents), 100, 30, Some((8., 16.)));
    laid.rects.iter().map(|rect| rect.cols).collect()
}

#[test]
fn two_huge_fixed_sizes_share_the_frame_instead_of_overflowing() {
    let huge = Extent::Pixels(f64::MAX / 4.);
    assert!(row(&[huge, huge]).valid());
    assert_eq!(cols(&[huge, huge]), [49, 50]);
}

#[test]
fn huge_fixed_sizes_beside_a_weight_leave_no_pane_outside_the_frame() {
    let huge = Extent::Pixels(1e30);
    for pane in cols(&[huge, huge, Extent::Weight(1.)]) {
        assert!((1..=100).contains(&pane), "{pane}");
    }
}

#[test]
fn a_usual_fixed_size_keeps_its_cells() {
    assert_eq!(cols(&[Extent::Pixels(240.), Extent::Weight(1.)]), [30, 69]);
}
