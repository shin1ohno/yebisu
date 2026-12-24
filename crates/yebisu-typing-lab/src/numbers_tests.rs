use super::*;
use crate::test_support::typed;

fn session(program: &str, lang: &str) -> Loaded {
    let mut tape = typed("abc");
    tape.0.header.program = program.to_owned();
    tape.0.header.lang = lang.to_owned();
    Loaded::new("x".into(), tape.session())
}

#[test]
fn every_session_is_in_its_groups_and_once_in_the_total() {
    let loaded = [
        session("claude", "en"),
        session("claude", "ja"),
        session("zsh", "en"),
        session("nano", "en"),
    ];
    let profiles = Profile::list("rtt50,rtt100").unwrap_or_else(|error| panic!("{error}"));
    let table = numbers(&loaded, &profiles, "abc123", |count, work| {
        (0..count).map(work).collect()
    })
    .unwrap_or_else(|error| panic!("{error}"));
    let groups = table["nets"][1]["groups"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let sessions: Vec<_> = groups
        .iter()
        .map(|group| {
            (
                group["id"].as_str().unwrap_or_default(),
                group["new"]["sessions"].as_u64().unwrap_or(0),
            )
        })
        .collect();
    assert_eq!(
        sessions,
        [
            ("claude", 2),
            ("shells", 1),
            ("others", 1),
            ("japanese", 1),
            ("all", 4)
        ]
    );
    assert_eq!(groups[4]["old"]["visible_percent"], 0.0);
    assert_eq!(table["new"]["engine_commit"], "abc123");
}
