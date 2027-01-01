use super::*;
use crate::import::test_support::{ok, some};
use serde_json::Value;

/// Written by the owner's session search from its Python original (CC0-1.0):
/// `vendor/memory-mcp/conformance/session_codex_v1.jsonl` at 2b84f2a.
const VECTORS: &str = include_str!("../../tests/data/session_codex_v1.jsonl");

#[test]
fn the_same_lines_are_a_threads_own_as_in_the_session_search() {
    let mut sequences = 0;
    for vector in VECTORS.lines().skip(1) {
        let vector: Value = ok(serde_json::from_str(vector));
        if vector["op"] != "index_sequence" {
            continue;
        }
        sequences += 1;
        let thread = some(vector["input"]["session_id"].as_str());
        let mut inherit = Inherit::default();
        let records = some(vector["input"]["records"].as_array());
        let expected = some(vector["expect"].as_array());
        assert_eq!(records.len(), expected.len());
        for (record, expected) in records.iter().zip(expected) {
            let text = record.to_string();
            let raw: &Raw = ok(serde_json::from_str(&text));
            let kind = small(field(raw, "type")).unwrap_or_default();
            let accept =
                inherit.accept(thread, &kind, field(raw, "payload"), field(raw, "ordinal"));
            let id = &vector["id"];
            assert_eq!(Some(accept), expected["accept"].as_bool(), "{id}: {text}");
            let state = &expected["state"];
            let is_set = |name: &str| state[name].as_bool().unwrap_or_default();
            assert_eq!(
                inherit,
                Inherit {
                    next_ordinal: some(state["next_ordinal"].as_u64()),
                    header_seen: is_set("header_seen"),
                    forked: is_set("forked"),
                    start_ordinal: state["start_ordinal"].as_u64(),
                    own_started: is_set("own_started"),
                },
                "{id}: {text}"
            );
        }
    }
    assert_eq!(sequences, 60);
}
