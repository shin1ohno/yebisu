use super::*;
use crate::core::herdr_doc::{Intent, apply, check_write, parse_view};

fn tab(id: &str, terminals: &[&str]) -> Value {
    let blocks = terminals.iter().map(|terminal| {
        json!({"id": format!("p{terminal}"), "type": "block", "content": {"terminal": terminal},
            "later": terminal})
    });
    json!({"id": id, "name": id, "later": {"kept": id}, "root":
        {"id": id, "type": "row", "children": blocks.collect::<Vec<_>>()}})
}

fn document() -> Value {
    json!({"later": 1, "spaces": [
        {"id": "s0", "name": "zero", "tabs": [tab("z", &["t9"])]},
        {"id": "s1", "name": "one", "folder": "/one",
            "tabs": [tab("a", &["t1"]), tab("b", &["t2", "t3"]), tab("c", &["t4"])]},
    ]})
}

/// `intent` applied through the gates every write passes.
#[track_caller]
fn written(value: &Value, intent: &Intent) -> Option<Value> {
    match apply(value, intent).unwrap_or_else(|e| panic!("{intent:?}: {e}")) {
        Applied::Unchanged => None,
        Applied::Changed(next) => {
            check_write(value, &next, intent).unwrap_or_else(|e| panic!("{intent:?}: {e}"));
            Some(next)
        }
    }
}

fn order(value: &Value, space: usize) -> Vec<String> {
    let view = parse_view(value).unwrap_or_else(|e| panic!("{e}"));
    let tabs = view.spaces[space].tabs.iter();
    tabs.map(|tab| tab.id.clone()).collect()
}

fn reorder(id: &str, to: &str, after: bool) -> Intent {
    Intent::ReorderTab {
        id: id.into(),
        to: to.into(),
        after,
    }
}

#[test]
fn issue_1003_a_tab_moves_and_takes_everything_with_it() {
    let value = document();
    for (id, to, after, expected) in [
        ("a", "c", true, ["b", "c", "a"]),
        ("c", "a", false, ["c", "a", "b"]),
        ("a", "b", true, ["b", "a", "c"]),
        ("c", "b", false, ["a", "c", "b"]),
    ] {
        let next = written(&value, &reorder(id, to, after));
        let next = next.unwrap_or_else(|| panic!("{id} stayed"));
        assert_eq!(order(&next, 1), expected);
        assert_eq!(order(&next, 0), ["z"]);
        let moved = next["spaces"][1]["tabs"].as_array();
        let before = value["spaces"][1]["tabs"].as_array();
        let same = |tab: &Value| before.is_some_and(|before| before.contains(tab));
        assert!(moved.is_some_and(|moved| moved.iter().all(same)));
    }
    // Where it is already, beside a tab of another space, or gone.
    for (id, to, after) in [
        ("a", "b", false),
        ("a", "z", true),
        ("a", "gone", true),
        ("gone", "a", true),
        ("a", "a", true),
    ] {
        assert_eq!(written(&value, &reorder(id, to, after)), None, "{id} {to}");
    }
}

/// The gate lets nothing but the move through.
#[test]
fn issue_1003_a_move_that_changes_more_is_not_written() {
    let value = document();
    let intent = reorder("a", "c", true);
    let mut next = written(&value, &intent).unwrap_or_else(|| panic!("no move"));
    next["spaces"][1]["tabs"][0]["name"] = json!("other");
    assert!(check_write(&value, &next, &intent).is_err());
}

fn returning(tab: &str, index: usize, panes: &[(&str, &str)]) -> Returning {
    let new = panes.iter().map(|(_, new)| *new).collect::<Vec<_>>();
    let mut root = self::tab(tab, &new)["root"].take();
    root["children"][0]["later"] = Value::Null;
    Returning {
        space: ("s1".into(), "one".into(), "/one".into()),
        tab_id: tab.into(),
        name: "mine".into(),
        index,
        root,
        panes: panes
            .iter()
            .map(|(old, new)| ((*old).into(), (*new).into()))
            .collect(),
        beside: None,
        fresh: ("pnew".into(), "cnew".into()),
    }
}

fn put(closed: &Returning) -> Intent {
    Intent::PutBack(Box::new(closed.clone()))
}

#[test]
fn issue_1243_a_tab_still_in_the_document_gets_its_new_terminals() {
    let value = document();
    let closed = returning("b", 1, &[("t2", "n2"), ("t3", "n3")]);
    let next = written(&value, &put(&closed)).unwrap_or_else(|| panic!("unchanged"));
    let text = value.to_string();
    let text = text.replace(r#"{"terminal":"t2"}"#, r#"{"terminal":"n2"}"#);
    let text = text.replace(r#"{"terminal":"t3"}"#, r#"{"terminal":"n3"}"#);
    assert_eq!(next.to_string(), text, "nothing else moved");
    // Sent again after a lost answer, it does nothing.
    assert_eq!(written(&next, &put(&closed)), None);
}

#[test]
fn issue_1243_a_removed_tab_or_space_is_made_again() {
    let mut value = document();
    value["spaces"][1]["tabs"]
        .as_array_mut()
        .map(|t| t.remove(1));
    let closed = returning("b", 1, &[("t2", "n2"), ("t3", "n3")]);
    let next = written(&value, &put(&closed)).unwrap_or_else(|| panic!("unchanged"));
    assert_eq!(order(&next, 1), ["a", "b", "c"]);
    let tab = &next["spaces"][1]["tabs"][1];
    assert_eq!((&tab["name"], &tab["root"]), (&json!("mine"), &closed.root));
    // A place past the end is the end.
    let last = Returning {
        index: 9,
        ..closed.clone()
    };
    let next = written(&value, &put(&last)).unwrap_or_else(|| panic!("unchanged"));
    assert_eq!(order(&next, 1), ["a", "c", "b"]);
    for gone in [json!({"spaces": []}), Value::Null] {
        let next = written(&gone, &put(&closed)).unwrap_or_else(|| panic!("unchanged"));
        let space = &next["spaces"][0];
        assert_eq!(
            (&space["id"], &space["name"], &space["folder"]),
            (&json!("s1"), &json!("one"), &json!("/one"))
        );
        assert_eq!(space["tabs"][0]["id"], json!("b"));
    }
    let mut empty = document();
    empty["spaces"][1]["tabs"] = Value::Null;
    let next = written(&empty, &put(&closed)).unwrap_or_else(|| panic!("unchanged"));
    assert_eq!(order(&next, 1), ["b"]);
}

#[test]
fn issue_1243_a_removed_pane_goes_beside_its_old_neighbour() {
    let mut value = document();
    let children = value["spaces"][1]["tabs"][1]["root"]["children"].as_array_mut();
    children.map(|children| children.remove(1));
    let closed = Returning {
        beside: Some(("t2".into(), Axis::Column)),
        ..returning("b", 1, &[("t3", "n3")])
    };
    let next = written(&value, &put(&closed)).unwrap_or_else(|| panic!("unchanged"));
    let view = parse_view(&next).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(view.spaces[1].tabs[1].terminals, ["t2", "n3"]);
    let turned = &next["spaces"][1]["tabs"][1]["root"]["children"][0];
    assert_eq!(turned["type"], json!("column"));
    // The neighbour left too: beside whatever the tab has.
    let closed = Returning {
        beside: Some(("gone".into(), Axis::Column)),
        ..closed
    };
    let next = written(&value, &put(&closed)).unwrap_or_else(|| panic!("unchanged"));
    let view = parse_view(&next).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(view.spaces[1].tabs[1].terminals, ["t2", "n3"]);
}
