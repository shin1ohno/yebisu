use super::*;
use crate::core::{kin, status::StatusMailbox};
use serde_json::{Value, json};
use std::sync::PoisonError;

fn terminals(list: Value) -> Vec<Terminal> {
    serde_json::from_value(list).unwrap_or_else(|error| panic!("terminals: {error}"))
}

#[test]
fn issue_214_only_a_plain_positive_number_is_a_count() {
    let count = |labels: Value| {
        let list = terminals(json!([{"address": "t1", "state": "live", "labels": labels}]));
        kin::facts(&list, ("", ""))
            .get("t1")
            .and_then(|facts| facts.count)
    };
    let three = |tone| Some(Count { value: 3, tone });
    assert_eq!(
        count(json!({"badge.count": "3", "badge.tone": "blocked"})),
        three(Tone::Blocked)
    );
    assert_eq!(
        count(json!({"badge.count": "3", "badge.tone": "pink"})),
        three(Tone::Plain)
    );
    let long = "9".repeat(40);
    for bad in ["", "0", "-1", "+3", "2x", " 3", &long] {
        assert_eq!(count(json!({"badge.count": bad})), None, "{bad:?}");
    }
}

/// The poll draws again for a changed label or program alone, once.
#[test]
fn issue_214_a_label_change_alone_is_news() {
    let mailbox = StatusMailbox::default();
    let says = |labels: Value| {
        let list = terminals(json!([{"address": "t1", "state": "live", "labels": labels}]));
        let statuses = mailbox.note_now(&list);
        mailbox.publish(statuses)
    };
    assert!(says(json!({})));
    assert!(says(json!({"badge.count": "1"})));
    assert!(!says(json!({"badge.count": "1"})));
    assert!(says(json!({})), "the count goes with its label");
    assert_eq!(mailbox.facts().get("t1").and_then(|fact| fact.count), None);
}

#[test]
fn issue_125_the_program_is_read_from_what_runs_now() {
    let program = |terminal: Value| {
        let mut terminal = terminal;
        terminal["address"] = json!("t1");
        terminal["state"] = json!("live");
        let list = terminals(json!([terminal]));
        kin::facts(&list, ("", ""))
            .get("t1")
            .map(|fact| fact.program.clone())
    };
    let runs = |argv: Value| json!({"argv": ["zsh"], "foreground": {"pid": 1, "argv": argv}});
    for (argv, name) in [
        (json!(["/usr/local/bin/copilot", "--secret"]), "copilot"),
        (json!(["node", "/opt/bin/copilot"]), "copilot"),
        (json!(["C:\\Tools\\claude.exe"]), "claude"),
        (json!(["-zsh"]), "zsh"),
        (json!(["node"]), "node"),
    ] {
        assert_eq!(program(runs(argv.clone())).as_deref(), Some(name), "{argv}");
    }
    let named = json!({"foreground": {"pid": 1, "name": "claude.exe"}});
    assert_eq!(program(named).as_deref(), Some("claude"));
    assert_eq!(program(runs(json!(["evil\nname"]))).as_deref(), Some(""));
    assert_eq!(program(runs(json!(["x".repeat(65)]))).as_deref(), Some(""));
}

/// Other sessions' facts come with the discovery poll and go when it fails.
#[test]
fn issue_214_other_sessions_have_counts_too() -> crate::Result<()> {
    use crate::core::{SessionList, record_discovery};
    let list = SessionList::default();
    let output = br#"["external",["c0ffee",[{"address":"t1","state":"live","labels":{"badge.count":"2"}}]]]"#;
    assert!(record_discovery(&list, None, "test-host", Some(output))?);
    let count = || {
        let lists = list.lock().unwrap_or_else(PoisonError::into_inner);
        let facts = lists.discovery.facts.get("external")?.get("t1")?.count;
        facts.map(|count| count.value)
    };
    assert_eq!(count(), Some(2));
    let output = br#"["external",["c0ffee",[{"address":"t1","state":"live"}]]]"#;
    assert!(record_discovery(&list, None, "test-host", Some(output))?);
    assert_eq!(count(), None);
    Ok(())
}

/// herdr-app issue 1780: a bell reaches the session once, for its terminal.
#[test]
fn issue_1780_a_bell_is_kept_for_its_terminal_once() -> crate::Result<()> {
    let list = SessionList::default();
    let ids = [TerminalId::new("t1")?, TerminalId::new("t2")?];
    let mut screens = [Screen::default(), Screen::default()];
    screens[1].apply(sheprd_backend::SurfaceUpdate::Bell);
    screens[1].apply(sheprd_backend::SurfaceUpdate::Bell);
    for expected in [vec!["t2".to_owned()], Vec::new()] {
        ring(&list, &mut screens, &ids);
        let mut lists = list.lock().unwrap_or_else(PoisonError::into_inner);
        let rung = std::mem::take(&mut lists.rung);
        assert_eq!(rung.into_iter().collect::<Vec<_>>(), expected);
    }
    Ok(())
}
