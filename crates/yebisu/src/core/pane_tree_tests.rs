use super::pane_tree::{Axis, Child, Extent, Node};

fn ids(i: usize) -> (String, String) {
    (format!("pane-{i}"), format!("split-{i}"))
}

/// Splits the last leaf `count - 1` times, alternating axes: a chain as deep
/// as it is long.
fn chain(count: usize) -> Node {
    let mut tree = Node::leaf("0");
    for i in 1..count {
        let axis = if i % 2 == 0 { Axis::Row } else { Axis::Column };
        assert!(tree.split(&(i - 1).to_string(), &i.to_string(), ids(i), axis));
    }
    tree
}

#[test]
fn splits_focused_leaves_without_a_count_limit() {
    for count in [3, 4, 17, 64] {
        let tree = chain(count);
        assert!(tree.valid(), "{count}");
        assert_eq!(
            tree.terminals(),
            (0..count).map(|i| i.to_string()).collect::<Vec<_>>()
        );
    }
    let mut tree = chain(64);
    let before = tree.clone();
    assert!(!tree.split("missing", "other", ids(100), Axis::Row));
    // A terminal already in the tree, or a reused node id, is refused.
    assert!(!tree.split("0", "63", ids(100), Axis::Row));
    assert!(!tree.split("0", "new", ("pane-1".into(), "x".into()), Axis::Row));
    assert_eq!(tree, before);
}

#[test]
fn a_split_along_the_parents_axis_joins_it_and_halves_the_target() {
    let mut tree = Node::flat(&["a", "b"], false);
    assert!(tree.split("b", "c", ids(1), Axis::Row));
    let Node::Split { axis, children, .. } = &tree else {
        panic!("row expected");
    };
    assert_eq!(*axis, Axis::Row);
    let extents: Vec<_> = children.iter().map(|c| c.extent).collect();
    assert_eq!(
        extents,
        vec![
            Extent::Weight(1.0),
            Extent::Weight(0.5),
            Extent::Weight(0.5)
        ]
    );
    // Across the parent's axis the target is wrapped in its place.
    assert!(tree.split("a", "d", ids(2), Axis::Column));
    assert_eq!(tree.terminals(), ["a", "d", "b", "c"]);
    assert_eq!(tree.parent_axis("d"), Some(Axis::Column));
    assert_eq!(tree.parent_axis("b"), Some(Axis::Row));
    assert!(tree.valid());
}

#[test]
fn removing_a_leaf_collapses_its_parent_and_keeps_pane_order() {
    let mut tree = Node::flat(&["a", "b"], false);
    assert!(tree.split("b", "c", ids(1), Axis::Column));
    assert!(tree.split("c", "d", ids(2), Axis::Row));
    assert_eq!(tree.terminals(), ["a", "b", "c", "d"]);
    let wrapped = tree.clone();
    assert!(tree.remove("c"));
    assert_eq!(tree.terminals(), ["a", "b", "d"]);
    // `d` took the place of the row that held `c` and `d`.
    assert_eq!(tree.parent_axis("d"), Some(Axis::Column));
    assert!(tree.valid());
    assert!(tree.remove("b"));
    assert_eq!(tree.terminals(), ["a", "d"]);
    assert_eq!(tree.parent_axis("d"), Some(Axis::Row));
    assert!(tree.remove("a"));
    assert_eq!(tree.terminals(), ["d"]);
    // The last leaf stays: the tab closes instead.
    assert!(!tree.remove("d"));
    let pruned = wrapped
        .retain(|t| t != "a" && t != "d")
        .unwrap_or_else(|| panic!("leaves left"));
    assert_eq!(pruned.terminals(), ["b", "c"]);
    assert_eq!(pruned.parent_axis("c"), Some(Axis::Column));
    assert!(wrapped.retain(|_| false).is_none());
}

#[test]
fn turning_a_split_changes_only_the_nearest_parent() {
    let mut tree = Node::flat(&["a", "b"], false);
    assert!(tree.split("b", "c", ids(1), Axis::Column));
    let (path, axis) = tree.turn_parent("c").unwrap_or_else(|| panic!("parent"));
    assert_eq!((path, axis), (vec![1], Axis::Row));
    assert_eq!(tree.parent_axis("a"), Some(Axis::Row));
    assert_eq!(Node::leaf("a").turn_parent("a"), None);
}

#[test]
fn accepts_nary_mixed_extents_and_rejects_duplicate_or_invalid_nodes() {
    let mut tree = Node::Split {
        id: "root".into(),
        axis: Axis::Row,
        children: vec![
            Child {
                extent: Extent::Pixels(280.0),
                node: Node::Terminal {
                    id: "pane-a".into(),
                    terminal: "a".into(),
                },
            },
            Child {
                extent: Extent::Weight(2.0),
                node: Node::leaf("b"),
            },
            Child {
                extent: Extent::Weight(1.0),
                node: Node::leaf("c"),
            },
        ],
    };
    assert!(tree.valid());
    assert!(tree.split("b", "d", ("pane-d".into(), "nested".into()), Axis::Column));
    assert_eq!(tree.terminals(), vec!["a", "b", "d", "c"]);
    assert!(tree.valid());
    assert_eq!(Node::from_json(&tree.to_json()), Some(tree.clone()));
    if let Node::Split { children, .. } = &mut tree {
        children[0].extent = Extent::Weight(f64::NAN);
    }
    assert!(!tree.valid());
    let duplicate = Node::Split {
        id: "root".into(),
        axis: Axis::Row,
        children: vec![
            Child {
                extent: Extent::Weight(1.0),
                node: Node::leaf("a"),
            },
            Child {
                extent: Extent::Weight(1.0),
                node: Node::leaf("a"),
            },
        ],
    };
    assert!(!duplicate.valid());
    let lonely = Node::Split {
        id: "root".into(),
        axis: Axis::Row,
        children: vec![Child {
            extent: Extent::Weight(1.0),
            node: Node::leaf("a"),
        }],
    };
    assert!(!lonely.valid());
}

#[test]
fn deep_trees_round_trip_through_json() {
    // The file's nesting does not grow with depth: a JSON reader refuses
    // more than 128 levels, and this chain is 199 splits deep.
    let deep = chain(200);
    assert_eq!(deep.depth(), 199);
    let text = serde_json::to_string(&deep.to_json()).unwrap_or_default();
    let read: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    assert_eq!(Node::from_json(&read), Some(deep));
    let tree = chain(33);
    let json = tree.to_json();
    let back = Node::from_json(&json).unwrap_or_else(|| panic!("readable"));
    assert_eq!(back, tree);
    assert!(back.valid());
    assert!(Node::from_json(&serde_json::json!({"id": "x", "type": "stack"})).is_none());
}

#[test]
fn fresh_ids_never_repeat_an_existing_id() {
    let tree = chain(5);
    let id = tree.fresh_id("split-");
    assert!(!tree.to_json().to_string().contains(&format!("\"{id}\"")));
}
