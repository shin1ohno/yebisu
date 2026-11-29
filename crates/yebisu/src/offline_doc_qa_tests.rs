use super::{allowed, host_index};

#[test]
fn offline_doc_fixture_requires_every_prerequisite() {
    assert!(allowed(true, true, true, true, true, true, true));
    assert!(!allowed(false, true, true, true, true, true, true));
    assert!(!allowed(true, false, true, true, true, true, true));
    assert!(!allowed(true, true, false, true, true, true, true));
    assert!(!allowed(true, true, true, false, true, true, true));
    assert!(!allowed(true, true, true, true, false, true, true));
    assert!(!allowed(true, true, true, true, true, false, true));
    assert!(!allowed(true, true, true, true, true, true, false));
}

#[test]
fn offline_doc_fixture_refuses_unknown_host() {
    assert_eq!(host_index("qa-alpha"), Some(0));
    assert_eq!(host_index("qa-beta"), Some(1));
    assert_eq!(host_index("other"), None);
}

#[test]
fn offline_doc_observation_serializes_only_supplied_rows_without_mutation() {
    use crate::shell::{
        HerdrKind,
        sidebar::model::{HostEntry, HostLink, OfflineReason, SpaceInput, space_entry},
        sidebar_list::{ListRow, ListSpace},
    };
    let mut host = HostEntry::new(
        "qa-alpha",
        HerdrKind::Herdr2,
        HostLink::Offline(OfflineReason::NotConnected),
    );
    host.generation = 7;
    let entry = space_entry(
        HerdrKind::Herdr2,
        SpaceInput {
            id: "default\0one".into(),
            name: "One".into(),
            tabs: 2,
            branch: None,
            current: false,
        },
        &[],
    );
    let rows = vec![ListRow::Space(ListSpace {
        host: "qa-alpha".into(),
        kind: HerdrKind::Herdr2,
        boot: String::new(),
        generation: 7,
        entry,
    })];
    let before = rows.clone();
    let observed = super::projected_rows(&[host], &rows);
    assert_eq!(observed["spaces"][0]["id"], "default\0one");
    assert_eq!(observed["spaces"][0]["tabs"], 2);
    assert_eq!(observed["hosts"][0]["generation"], 7);
    assert_eq!(rows, before);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&observed.to_string())
            .unwrap_or_else(|e| panic!("json: {e}")),
        observed
    );
}

#[test]
fn offline_doc_receipts_keep_host_terminal_and_bytes() {
    let receipts = vec![vec![("t30".to_owned(), b"marker".to_vec())], vec![]];
    let encoded = super::receipt_value(&receipts);
    assert_eq!(encoded[0][0][0], "t30");
    assert_eq!(
        encoded[0][0][1],
        serde_json::json!([109, 97, 114, 107, 101, 114])
    );
    assert_eq!(encoded[1], serde_json::json!([]));
}
