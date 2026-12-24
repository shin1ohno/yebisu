use super::*;
use serde_json::json;

fn terminals(value: &serde_json::Value) -> Vec<Terminal> {
    serde_json::from_value(value.clone()).unwrap_or_else(|error| panic!("terminals: {error}"))
}

/// herdr-app's docs/labels.md: a missing or damaged `herdr.seen` is not 0,
/// and an empty `herdr.pinned` does not pin.
#[test]
fn labels_are_read_as_the_other_clients_write_them() {
    let list = json!([
        {"address": "t1", "state": "live", "turn": 4,
         "labels": {"herdr.seen": "3", "herdr.pinned": "1", "mine": "x"}},
        {"address": "t2", "state": "live", "labels": {"herdr.seen": "soon", "herdr.pinned": ""}},
        {"address": "t3", "state": "live", "turn": 0},
    ]);
    let read = read(&terminals(&list), &turns(&list));
    assert_eq!(
        read.get("t1"),
        Some(&AgentLabels {
            seen: Some(3),
            turn: Some(4),
            pinned: true
        })
    );
    assert_eq!(read.get("t2"), None, "nothing it says holds");
    let turn = read.get("t3").map(|labels| (labels.seen, labels.turn));
    assert_eq!(turn, Some((None, Some(0))));
}
