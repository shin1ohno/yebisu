//! N panes in the `herdr-app` document: terminal-only rows and columns of
//! any shape are drawn as their tree and changed in place; anything else
//! stays protected.
use super::super::herdr_doc::{
    Applied, Axis, DocError, Drawable, Intent, MigratedTab, apply, check_write, parse_view,
};
use super::super::pane_tree::{Extent, Node};
use serde_json::{Value, json};

type Outcome = Result<(), Box<dyn std::error::Error>>;

macro_rules! fixture {
    ($name:literal) => {
        serde_json::from_str::<Value>(include_str!(concat!(
            "../../fixtures/herdr-app/",
            $name,
            ".json"
        )))?
    };
}

fn changed(applied: Applied) -> Result<Value, String> {
    match applied {
        Applied::Changed(value) => Ok(value),
        Applied::Unchanged => Err("unchanged".into()),
    }
}

fn split(terminal: &str, axis: Axis, new: &str) -> Intent {
    Intent::Split {
        terminal: terminal.into(),
        axis,
        new_pane: format!("p-{new}"),
        new_container: format!("s-{new}"),
        new_terminal: new.into(),
    }
}

/// Applies `intent`, checks it as the writer does, and returns the result.
fn written(value: &Value, intent: &Intent) -> Result<Value, Box<dyn std::error::Error>> {
    let next = changed(apply(value, intent)?)?;
    check_write(value, &next, intent).map_err(|e| format!("{e}"))?;
    Ok(next)
}

fn terminals(value: &Value) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    Ok(parse_view(value)?.spaces[0].tabs[0].terminals.clone())
}

#[test]
fn nested_mixed_trees_are_drawn_as_their_own_tree() -> Outcome {
    let view = parse_view(&fixture!("tree-nested-panes"))?;
    let tab = &view.spaces[0].tabs[0];
    assert_eq!(tab.terminals, ["t1", "t2", "t3", "t4"]);
    assert_eq!(tab.drawable, Drawable::Many);
    assert!(tab.writable);
    let tree = tab.tree.clone().ok_or("tree")?;
    assert!(tree.valid());
    assert_eq!(tree.terminals(), ["t1", "t2", "t3", "t4"]);
    assert_eq!(tree.parent_axis("t1"), Some(Axis::Row));
    assert_eq!(tree.parent_axis("t2"), Some(Axis::Column));
    assert_eq!(tree.parent_axis("t4"), Some(Axis::Row));
    let Node::Split { id, children, .. } = &tree else {
        return Err("root split".into());
    };
    // Node ids are the document's, distinct from the terminals.
    assert_eq!(id, "tb00000000000000000000000000000021");
    assert_eq!(children[0].extent, Extent::Pixels(320.0));
    assert_eq!(children[1].extent, Extent::Weight(2.0));
    assert_eq!(
        tree.path_of("t4")
            .and_then(|path| tree
                .at(&path[..path.len() - 1])
                .and_then(|node| match node {
                    Node::Split { children, .. } => Some(children[1].extent),
                    Node::Terminal { .. } => None,
                })),
        Some(Extent::Weight(3.0))
    );
    let many = parse_view(&fixture!("tree-many-panes"))?;
    let tab = &many.spaces[0].tabs[0];
    assert_eq!(tab.terminals.len(), 17);
    assert_eq!(tab.drawable, Drawable::Many);
    assert_eq!(
        tab.tree.as_ref().map(|tree| tree.terminals().len()),
        Some(17)
    );
    // The three-pane fixture, two panes before N panes, is drawn now too.
    let three = parse_view(&fixture!("tree-three-panes"))?;
    assert_eq!(three.spaces[0].tabs[0].drawable, Drawable::Many);
    Ok(())
}

#[test]
fn unsupported_layouts_are_protected_not_converted() -> Outcome {
    for (name, value) in [
        ("tree-stack", fixture!("tree-stack")),
        ("tree-mod", fixture!("tree-mod")),
        ("tree-float", fixture!("tree-float")),
        ("tree-tab-agent", fixture!("tree-tab-agent")),
    ] {
        let view = parse_view(&value)?;
        let tab = &view.spaces[0].tabs[0];
        assert_eq!(tab.drawable, Drawable::Not, "{name}");
        assert!(!tab.writable && tab.tree.is_none(), "{name}");
        // Every terminal of the tab is still listed for the navigator.
        assert!(!tab.terminals.is_empty() || name == "tree-mod", "{name}");
        if let Some(first) = tab.terminals.first() {
            assert!(
                matches!(
                    apply(&value, &split(first, Axis::Row, "tnew")),
                    Err(DocError::Undrawable)
                ),
                "{name}"
            );
        }
        let root = tab.id.clone();
        for intent in [
            Intent::SetAxis {
                container: root.clone(),
                axis: Axis::Column,
            },
            Intent::SetWeights {
                container: root,
                weights: vec![1.0, 1.0],
            },
        ] {
            assert!(
                matches!(apply(&value, &intent), Err(DocError::Missing(_))),
                "{name}"
            );
        }
    }
    // A root block: drawn, but splitting it would move the tab's id.
    let root_block = json!({"spaces": [{"tabs": [{"id": "tba", "root": {"id": "tba",
        "type": "block", "content": {"terminal": "t1"}}}]}]});
    let tab = &parse_view(&root_block)?.spaces[0].tabs[0];
    assert_eq!(tab.drawable, Drawable::One);
    assert!(!tab.writable);
    assert!(matches!(
        apply(&root_block, &split("t1", Axis::Row, "t2")),
        Err(DocError::Undrawable)
    ));
    Ok(())
}

#[test]
fn splits_grow_a_tab_from_one_pane_to_four_and_read_back() -> Outcome {
    let mut doc = json!({"spaces": [{"id": "sp1", "name": "", "folder": "/x", "tabs": [
        {"id": "tb1", "name": "", "root": {"id": "tb1", "type": "row", "children": [
            {"id": "p1", "type": "block", "content": {"terminal": "t1"}}]}}]}]});
    doc = written(&doc, &split("t1", Axis::Row, "t2"))?;
    assert_eq!(terminals(&doc)?, ["t1", "t2"]);
    doc = written(&doc, &split("t2", Axis::Column, "t3"))?;
    assert_eq!(terminals(&doc)?, ["t1", "t2", "t3"]);
    // The focused pane is in the second branch: the write finds it there.
    doc = written(&doc, &split("t3", Axis::Row, "t4"))?;
    assert_eq!(terminals(&doc)?, ["t1", "t2", "t3", "t4"]);
    let tab = &parse_view(&doc)?.spaces[0].tabs[0];
    assert_eq!(tab.drawable, Drawable::Many);
    let tree = tab.tree.clone().ok_or("tree")?;
    assert_eq!(tree.parent_axis("t2"), Some(Axis::Column));
    assert_eq!(tree.parent_axis("t4"), Some(Axis::Row));
    assert_eq!(doc["spaces"][0]["tabs"][0]["root"]["id"], "tb1");
    // The same split again changes nothing.
    assert_eq!(
        apply(&doc, &split("t3", Axis::Row, "t4"))?,
        Applied::Unchanged
    );
    Ok(())
}

#[test]
fn a_split_deep_in_a_document_keeps_every_other_key() -> Outcome {
    let original = fixture!("tree-nested-panes");
    let next = written(&original, &split("t3", Axis::Column, "t5"))?;
    assert_eq!(terminals(&next)?, ["t1", "t2", "t3", "t5", "t4"]);
    // Unknown fields of the tree and of the space survive the write.
    let root = &next["spaces"][0]["tabs"][0]["root"];
    assert_eq!(root["x-future-node"], json!({"keep": true}));
    assert_eq!(root["children"][1]["children"][0]["x-future-block"], "kept");
    assert_eq!(next["spaces"][0]["x-future-space"], 1);
    assert_eq!(root["children"][0]["size"], json!({"px": 320}));
    Ok(())
}

#[test]
fn resize_and_turn_change_one_container_in_place() -> Outcome {
    let original = fixture!("tree-nested-panes");
    let weights = Intent::SetWeights {
        container: "s00000000000000000000000000000025".into(),
        weights: vec![2.0, 5.0],
    };
    let next = written(&original, &weights)?;
    let row = &next["spaces"][0]["tabs"][0]["root"]["children"][1]["children"][1];
    assert_eq!(row["children"][0]["size"], json!({"weight": 2.0}));
    assert_eq!(row["children"][1]["size"], json!({"weight": 5.0}));
    assert_eq!(apply(&next, &weights)?, Applied::Unchanged);
    // A px child becomes a weight; the wrong number of weights is refused.
    let root = Intent::SetWeights {
        container: "tb00000000000000000000000000000021".into(),
        weights: vec![1.0, 1.0],
    };
    let next = written(&original, &root)?;
    assert_eq!(
        next["spaces"][0]["tabs"][0]["root"]["children"][0]["size"],
        json!({"weight": 1.0})
    );
    let wrong = Intent::SetWeights {
        container: "tb00000000000000000000000000000021".into(),
        weights: vec![1.0, 1.0, 1.0],
    };
    assert!(matches!(
        apply(&original, &wrong),
        Err(DocError::Undrawable)
    ));
    let turn = Intent::SetAxis {
        container: "s00000000000000000000000000000023".into(),
        axis: Axis::Row,
    };
    let next = written(&original, &turn)?;
    let view = parse_view(&next)?;
    let tree = view.spaces[0].tabs[0].tree.clone().ok_or("tree")?;
    assert_eq!(tree.parent_axis("t2"), Some(Axis::Row));
    assert_eq!(apply(&next, &turn)?, Applied::Unchanged);
    // The root keeps the tab's id when it turns.
    let turn_root = Intent::SetAxis {
        container: "tb00000000000000000000000000000021".into(),
        axis: Axis::Column,
    };
    let next = written(&original, &turn_root)?;
    assert_eq!(
        next["spaces"][0]["tabs"][0]["root"]["id"],
        "tb00000000000000000000000000000021"
    );
    assert_eq!(next["spaces"][0]["tabs"][0]["root"]["type"], "column");
    Ok(())
}

#[test]
fn a_saved_tree_moves_in_as_its_own_tree() -> Outcome {
    let mut tree = Node::flat(&["t1", "t2"], false);
    assert!(tree.split("t2", "t3", ("p3".into(), "s3".into()), Axis::Column));
    // The new ids the migration gives (doc_tabs::migrated_tree).
    let mut moved = tree.clone();
    if let Node::Split { id, children, .. } = &mut moved {
        *id = "tbm".into();
        if let Node::Split { id, .. } = &mut children[1].node {
            *id = "sm".into();
        }
    }
    let intent = Intent::Migrate {
        space_id: "spm".into(),
        tabs: vec![MigratedTab {
            tab_id: "tbm".into(),
            panes: vec![
                ("p-t1".into(), "t1".into()),
                ("p-t2".into(), "t2".into()),
                ("p3".into(), "t3".into()),
            ],
            vertical: false,
            tree: Some(moved),
        }],
    };
    let next = written(&Value::Null, &intent)?;
    let tab = &parse_view(&next)?.spaces[0].tabs[0];
    assert_eq!(tab.terminals, ["t1", "t2", "t3"]);
    assert_eq!(tab.drawable, Drawable::Many);
    assert_eq!(
        tab.tree.as_ref().and_then(|tree| tree.parent_axis("t3")),
        Some(Axis::Column)
    );
    assert_eq!(next["spaces"][0]["tabs"][0]["root"]["id"], "tbm");
    Ok(())
}

#[test]
fn a_document_tree_is_split_until_it_would_nest_too_deep() -> Outcome {
    let mut doc = json!({"spaces": [{"id": "sp1", "name": "", "folder": "/x", "tabs": [
        {"id": "tb1", "name": "", "root": {"id": "tb1", "type": "row", "children": [
            {"id": "p1", "type": "block", "content": {"terminal": "d0"}}]}}]}]});
    let mut last = 0;
    for i in 1..200 {
        let axis = if i % 2 == 0 { Axis::Row } else { Axis::Column };
        match apply(&doc, &split(&format!("d{}", i - 1), axis, &format!("d{i}"))) {
            Ok(Applied::Changed(next)) => {
                check_write(
                    &doc,
                    &next,
                    &split(&format!("d{}", i - 1), axis, &format!("d{i}")),
                )
                .map_err(|e| format!("{e}"))?;
                doc = next;
                last = i;
            }
            Err(DocError::TooDeep) => break,
            other => return Err(format!("{i}: {other:?}").into()),
        }
    }
    let tree = parse_view(&doc)?.spaces[0].tabs[0]
        .tree
        .clone()
        .ok_or("tree")?;
    assert_eq!(
        tree.depth(),
        super::MAX_DEPTH,
        "stopped at the bound, after {last}"
    );
    // The document still reads back through a JSON parser.
    let text = serde_json::to_string(&doc)?;
    let again: Value = serde_json::from_str(&text)?;
    assert_eq!(
        parse_view(&again)?.spaces[0].tabs[0].terminals.len(),
        last + 1
    );
    // A split along the target's own row or column adds a pane without
    // nesting: never refused for depth.
    let target = format!("d{last}");
    let axis = tree.parent_axis(&target).ok_or("axis")?;
    let joined = written(&doc, &split(&target, axis, "flat"))?;
    assert_eq!(terminals(&joined)?.len(), last + 2);
    Ok(())
}
