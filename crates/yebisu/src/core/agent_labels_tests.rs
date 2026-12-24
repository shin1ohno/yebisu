use super::*;
use serde_json::json;

/// herdr-app's docs/labels.md: any value but an empty one pins.
#[test]
fn the_shared_pin_label_is_read_as_the_other_clients_write_it() {
    let list = json!([
        {"address": "t1", "state": "live", "labels": {"herdr.pinned": "1", "mine": "x"}},
        {"address": "t2", "state": "live", "labels": {"herdr.pinned": ""}},
        {"address": "t3", "state": "live"},
    ]);
    let list: Vec<Terminal> =
        serde_json::from_value(list).unwrap_or_else(|error| panic!("terminals: {error}"));
    assert_eq!(pinned(&list), ["t1".to_owned()].into());
}
