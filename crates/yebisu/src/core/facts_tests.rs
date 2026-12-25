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

/// Only a live agent hears of its helper's finish: a shell, or a parent that
/// has ended, tells nobody, so the person is told.
#[test]
fn a_helper_has_a_live_agent_over_it() {
    let agent = json!({"state": "working", "app": "claude"});
    let shell = json!({"pid": 1, "argv": ["-zsh"]});
    let list = terminals(json!([
        {"address": "t1", "state": "live", "status": agent},
        {"address": "t2", "state": "live", "foreground": {"pid": 1, "argv": ["claude"]}},
        {"address": "t3", "state": "live", "foreground": shell},
        {"address": "t4", "state": "live", "foreground": shell, "parent": "t1"},
        // Its shell is back: the report is an earlier agent's.
        {"address": "t5", "state": "live", "status": agent, "pid": 1, "foreground": shell},
        {"address": "of1", "state": "live", "status": agent, "parent": "t1"},
        {"address": "of2", "state": "live", "status": agent, "parent": "c0ffee/t2"},
        {"address": "of3", "state": "live", "status": agent, "parent": "t3"},
        {"address": "of4", "state": "live", "status": agent, "parent": "t4"},
        {"address": "of5", "state": "live", "status": agent, "parent": "t5"},
        {"address": "of9", "state": "live", "status": agent, "parent": "t9"},
        // In a circle nobody is above.
        {"address": "x", "state": "live", "status": agent, "parent": "y"},
        {"address": "y", "state": "live", "status": agent, "parent": "x"},
    ]));
    let facts = kin::facts(&list, ("c0ffee", "pro-dev"));
    let helpers = facts
        .keys()
        .filter(|address| kin::is_helper(&facts, address));
    let helpers = helpers.map(String::as_str);
    assert_eq!(helpers.collect::<Vec<_>>(), ["of1", "of2", "of4", "t4"]);
}

/// Another session's helper is given to the one above its ended parent, and
/// a report left behind is not the next program's; a new core has others.
#[test]
fn another_sessions_ended_agents_are_remembered_for_its_core_only() -> crate::Result<()> {
    use crate::core::{SessionList, record_discovery};
    let list = SessionList::default();
    let agent = |address: &str, parent: Value| json!({"address": address, "state": "live", "argv": ["claude"], "parent": parent});
    let shell = |program: &str| {
        json!({"address": "t7", "state": "live", "argv": ["zsh"], "pid": 7,
            "status": {"app": "mine", "state": "working"},
            "foreground": {"pid": 9, "name": program, "argv": [program]}})
    };
    let (first, third) = (agent("t1", Value::Null), agent("t3", json!("t2")));
    let second = agent("t2", json!("t1"));
    let poll = |core: &str, terminals: Value| {
        let line = json!(["external", [core, terminals]]).to_string();
        record_discovery(&list, None, "test-host", Some(line.as_bytes()))?;
        let lists = list.lock().unwrap_or_else(PoisonError::into_inner);
        let facts = lists.discovery.facts.get("external");
        let parent = facts.and_then(|facts| facts.get("t3")?.parent.clone());
        let rows = lists.discovery.rows.iter().flatten();
        let reports = rows
            .flat_map(|row| &row.statuses)
            .filter(|entry| entry.address == "t7" && entry.status.is_some());
        Ok::<_, crate::Error>((parent, reports.count()))
    };
    let t = |parent: &str| Some(parent.to_owned());
    let all = json!([first, second, third, shell("mine")]);
    assert_eq!(poll("one", all.clone())?, (t("t2"), 1));
    assert_eq!(
        poll("one", json!([first, third, shell("zsh")]))?,
        (t("t1"), 0)
    );
    assert_eq!(
        poll("one", json!([first, third, shell("npm")]))?,
        (t("t1"), 0)
    );
    assert_eq!(poll("one", all)?, (t("t2"), 0));
    let other = json!([first, third, shell("mine")]);
    assert_eq!(poll("two", other)?, (t("t2"), 1), "another core");
    Ok(())
}
