//! The list itself: complete, and every order in it can be played.
use super::replay::{play, records, words};

/// Also the orders of faults only the app's wiring can have: the core at
/// least has to do the right thing with them.
#[test]
fn every_order_in_the_list_plays_without_a_fault() {
    for record in records() {
        let id = record["id"].as_str().unwrap_or_default().to_owned();
        let more = record["more"].as_array().cloned().unwrap_or_default();
        for (part, record) in std::iter::once(&record).chain(&more).enumerate() {
            if !words(record).is_empty() {
                play(&format!("{id} part {part}"), record);
            }
        }
    }
}

#[test]
fn the_list_has_all_61_faults() {
    let records = records();
    let ids: Vec<_> = records
        .iter()
        .filter_map(|record| record["id"].as_str())
        .collect();
    let expected: Vec<_> = (1..=61).map(|number| format!("F{number:02}")).collect();
    assert_eq!(ids, expected);
    for record in &records {
        let id = &record["id"];
        let text = |name: &str| record[name].as_str().unwrap_or_default();
        let title = text("ja").chars().count();
        assert!(
            (1..=40).contains(&title),
            "{id}: title of {title} characters"
        );
        assert_eq!(text("sha").len(), 7, "{id}");
        assert!(!text("put_back").is_empty(), "{id}");
        match text("layer") {
            "core" | "app" => assert!(!text("check").is_empty(), "{id}"),
            "none" => assert_eq!(text("check"), "", "{id}"),
            layer => panic!("{id}: layer {layer:?}"),
        }
    }
}
