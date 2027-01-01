use super::*;

#[test]
fn a_terminal_id_says_when_it_was_made() {
    // Made by 0.9.5: microseconds, then a counter.
    let now = Moment(1_798_106_100_000);
    assert_eq!(
        created("term_6635e2f8b9c8b1", now),
        Some(Moment(1_798_106_036_018))
    );
    assert_eq!(
        created("term_6635e2f8b9c8b12f", now),
        Some(Moment(1_798_106_036_018))
    );
    for strange in [
        "term_1",
        "term_zzzzzzzzzzzzzz",
        "",
        "pane_6635e2f8b9c8b1",
        "term_日本語日本語",
    ] {
        assert_eq!(created(strange, now), None, "{strange}");
    }
    assert_eq!(created("term_ffffffffffffff", now), None, "in the future");
}

#[test]
fn a_record_says_what_cannot_be_recorded() {
    let info = PaneInfo {
        pane_id: "w1:p2".to_owned(),
        terminal_id: "term_1".to_owned(),
        workspace_id: "w1".to_owned(),
        agent: Some("codex".to_owned()),
        agent_session: Some(crate::herdr1::api::AgentSession {
            value: "0198-ab".to_owned(),
            ..Default::default()
        }),
        cwd: Some("/work".to_owned()),
        ..PaneInfo::default()
    };
    let names = BTreeMap::from([("w1".to_owned(), "shop".to_owned())]);
    let made = record("herdr1:default", &info, &names, Moment(5));
    assert_eq!(made.origin, Origin::Herdr1);
    assert_eq!(
        (made.session.as_str(), made.address.as_str()),
        ("shop", "w1:p2")
    );
    assert_eq!(
        (made.core.as_str(), made.cwd.as_str()),
        ("herdr1:default", "/work")
    );
    assert_eq!(made.labels["agent_session"], "0198-ab");
    assert!(made.labels["herdr1.limits"].contains("no exit codes"));
    assert!(
        !made.labels.contains_key("agent_session_kind"),
        "empty facts are left out"
    );
    assert_eq!(
        record("s", &info, &BTreeMap::new(), Moment(5)).session,
        "w1"
    );
}

#[test]
fn a_quiet_pane_is_asked_less_often() {
    let start = Instant::now();
    let second = Duration::from_secs(1);
    let mut held = Held::new(
        TerminalUid([0; 16]),
        Record::default(),
        Pane::new(Moment(0)),
        start,
    );
    let mut pauses = Vec::new();
    for _ in 0..50 {
        held.stood_still(start, second);
        pauses.push((held.due - start).as_secs());
    }
    assert_eq!((pauses[0], pauses[20], pauses[49]), (1, 2, 4));
    held.moved(start, second);
    assert_eq!(held.due - start, second);
    // One that cannot be read is asked ever less, but never given up.
    for _ in 0..20 {
        held.failed(start, second);
    }
    assert_eq!((held.due - start).as_secs(), 256);
}
