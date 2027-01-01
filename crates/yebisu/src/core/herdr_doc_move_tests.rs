use super::super::herdr_doc::{Intent, WriteCheck, apply as write, check_write};
use super::*;

type Outcome = Result<(), Box<dyn std::error::Error>>;

fn block(terminal: &str) -> Value {
    json!({"id": format!("p-{terminal}"), "type": "block", "content": {"terminal": terminal}})
}

fn tab(id: &str, kind: &str, children: Vec<Value>) -> Value {
    json!({"id": id, "name": "", "root": {"id": id, "type": kind, "children": children}})
}

/// Space `s1` with `tb1` = row[t1, t2] and `tb2` = column[t3, t4], space
/// `s2` with `tb3` = row[t5], and fields yebisu does not know everywhere.
fn document() -> Value {
    let mut third = block("t3");
    third["zoom"] = json!({"unknown": true});
    third["size"] = json!({"weight": 3.0});
    json!({"later": [1], "spaces": [
        {"id": "s1", "name": "One", "x": 1, "tabs": [
            tab("tb1", "row", vec![block("t1"), block("t2")]),
            tab("tb2", "column", vec![third, block("t4")]),
        ]},
        {"id": "s2", "name": "Two", "tabs": [tab("tb3", "row", vec![block("t5")])]},
    ]})
}

fn intent(what: Moved, beside: &str, side: Side) -> Intent {
    Intent::Move {
        what,
        beside: beside.into(),
        side,
        new_container: "s-new".into(),
    }
}

/// Applies the move and checks it as the writer does.
fn written(value: &Value, intent: &Intent) -> Result<Value, Box<dyn std::error::Error>> {
    match write(value, intent)? {
        Applied::Changed(next) => {
            check_write(value, &next, intent)?;
            Ok(next)
        }
        Applied::Unchanged => Err("unchanged".into()),
    }
}

#[test]
fn issue_1648_a_tab_moves_beside_a_pane_with_its_panes_running() -> Outcome {
    let before = document();
    let moved = intent(Moved::Tab("tb2".into()), "t2", Side::Right);
    let after = written(&before, &moved)?;
    let view = parse_view(&after)?;
    assert_eq!(view.spaces[0].tabs.len(), 1);
    let tab = &view.spaces[0].tabs[0];
    assert_eq!((tab.id.as_str(), tab.writable), ("tb1", true));
    assert_eq!(tab.terminals, ["t1", "t2", "t3", "t4"]);
    let tree = tab.tree.clone().ok_or("tree")?;
    assert_eq!(tree.parent_axis("t2"), Some(Axis::Row));
    assert_eq!(tree.parent_axis("t3"), Some(Axis::Column), "still stacked");
    assert_eq!(tree.parent_axis("t4"), Some(Axis::Column));
    // The moved node is the tab's own root, unknown fields and sizes too.
    let root = &after["spaces"][0]["tabs"][0]["root"];
    assert_eq!(root["children"][2], before["spaces"][0]["tabs"][1]["root"]);
    // Everything else is byte for byte what it was.
    let mut undone = after.clone();
    undone["spaces"][0]["tabs"] = before["spaces"][0]["tabs"].clone();
    assert_eq!(
        serde_json::to_string(&undone)?,
        serde_json::to_string(&before)?
    );
    // The gate refuses a write that changed anything beside the move.
    let mut other = after.clone();
    other["spaces"][1]["name"] = json!("Three");
    assert_eq!(
        check_write(&before, &other, &moved),
        Err(WriteCheck::OutsidePath)
    );
    let mut lost = after;
    if let Some(children) = lost["spaces"][0]["tabs"][0]["root"]["children"].as_array_mut() {
        children.pop();
    }
    assert_eq!(
        check_write(&before, &lost, &moved),
        Err(WriteCheck::OutsidePath)
    );
    Ok(())
}

#[test]
fn a_tab_of_another_space_takes_its_empty_space_along() -> Outcome {
    let up = intent(Moved::Tab("tb3".into()), "t1", Side::Up);
    let after = written(&document(), &up)?;
    let view = parse_view(&after)?;
    assert_eq!(view.spaces.len(), 1);
    let first = &view.spaces[0].tabs[0];
    assert_eq!(first.terminals, ["t5", "t1", "t2"], "above t1");
    let tree = first.tree.clone().ok_or("tree")?;
    assert_eq!(tree.parent_axis("t5"), Some(Axis::Column));
    // One pane of a row moves as that pane, not as a row of it.
    let wrap = &after["spaces"][0]["tabs"][0]["root"]["children"][0];
    assert_eq!(wrap["children"][0], block("t5"));
    Ok(())
}

#[test]
fn a_pane_moves_within_its_tab_and_out_of_it() -> Outcome {
    let left = intent(Moved::Pane("t2".into()), "t1", Side::Left);
    let after = written(&document(), &left)?;
    assert_eq!(
        parse_view(&after)?.spaces[0].tabs[0].terminals,
        ["t2", "t1"]
    );
    let out = intent(Moved::Pane("t3".into()), "t5", Side::Down);
    let after = written(&document(), &out)?;
    let view = parse_view(&after)?;
    assert_eq!(view.spaces[0].tabs[1].terminals, ["t4"]);
    assert_eq!(view.spaces[1].tabs[0].terminals, ["t5", "t3"]);
    let node = &after["spaces"][1]["tabs"][0]["root"]["children"][0]["children"][1];
    assert_eq!(node["zoom"], json!({"unknown": true}));
    assert!(
        node.get("size").is_none(),
        "a size belongs to its old place"
    );
    Ok(())
}

#[test]
fn what_cannot_move_changes_nothing() {
    let mut value = document();
    for (what, beside) in [
        (Moved::Tab("tb1".into()), "t2"),
        (Moved::Pane("t2".into()), "t2"),
    ] {
        let result = write(&value, &intent(what, beside, Side::Right));
        assert!(matches!(result, Ok(Applied::Unchanged)), "{result:?}");
    }
    for (what, beside) in [
        (Moved::Tab("gone".into()), "t2"),
        (Moved::Pane("t2".into()), "gone"),
    ] {
        assert!(write(&value, &intent(what, beside, Side::Right)).is_err());
    }
    // A tab with a mod's pane neither gives nor takes one.
    let ask = json!({"id": "pm", "type": "block", "content": {"mod": "ask"}});
    if let Some(children) = value["spaces"][0]["tabs"][1]["root"]["children"].as_array_mut() {
        children.push(ask);
    }
    for (what, beside) in [
        (Moved::Tab("tb2".into()), "t2"),
        (Moved::Pane("t2".into()), "t3"),
    ] {
        let result = write(&value, &intent(what, beside, Side::Right));
        assert!(matches!(result, Err(DocError::Undrawable)), "{result:?}");
    }
}
