//! What a list says of its terminals beside their statuses: the parent of a
//! helper, the names, and that they are kept and forgotten with the list.
use super::*;
use crate::core::{
    SessionList, record_discovery,
    status::{PollPlan, StatusMailbox, StatusSource},
};
use serde_json::{Value, json};
use std::time::Duration;

type Outcome = Result<(), Box<dyn std::error::Error>>;

const OWN: (&str, &str) = ("c0ffee", "studio");

fn terminal(address: &str, fields: Value) -> Result<Terminal, serde_json::Error> {
    let mut value = json!({"address": address, "state": "live"});
    if let (Some(base), Some(extra)) = (value.as_object_mut(), fields.as_object()) {
        base.extend(extra.clone());
    }
    serde_json::from_value(value)
}

fn parent(facts: &Facts, address: &str) -> Option<String> {
    facts.get(address).and_then(|fact| fact.parent.clone())
}

/// A core may name a parent by its own id or name; the list says `t1`.
#[test]
fn a_parent_is_the_address_the_same_list_uses() -> Outcome {
    let list = [
        terminal("t1", json!({}))?,
        terminal("t2", json!({"parent": "t1"}))?,
        terminal("t3", json!({"parent": "c0ffee/t1"}))?,
        terminal("t4", json!({"parent": "studio/t1"}))?,
        terminal("box/t7", json!({"parent": "box/t9"}))?,
        terminal("t5", json!({"parent": "elsewhere/t1"}))?,
        terminal("t6", json!({"parent": "t6"}))?,
        terminal("t8", json!({"parent": null}))?,
    ];
    let facts = facts(&list, OWN);
    for (address, expected) in [
        ("t1", None),
        ("t2", Some("t1")),
        ("t3", Some("t1")),
        ("t4", Some("t1")),
        ("box/t7", Some("box/t9")),
        ("t5", Some("elsewhere/t1")),
        ("t6", None),
        ("t8", None),
    ] {
        assert_eq!(parent(&facts, address).as_deref(), expected, "{address}");
    }
    Ok(())
}

#[test]
fn parents_in_a_circle_end() -> Outcome {
    let list = [
        terminal("t1", json!({"parent": "t3"}))?,
        terminal("t2", json!({"parent": "t1"}))?,
        terminal("t3", json!({"parent": "t2"}))?,
        terminal("t4", json!({"parent": "t3"}))?,
    ];
    let facts = facts(&list, OWN);
    assert_eq!(above(&facts, "t2"), ["t1", "t3"]);
    assert_eq!(above(&facts, "t4"), ["t3", "t2", "t1"]);
    Ok(())
}

/// Host text is data: one line, bounded, and never a control character.
#[test]
fn a_fact_is_what_runs_there_now_in_one_short_line() -> Outcome {
    let long = "x".repeat(5_000);
    let list = [
        terminal(
            "t1",
            json!({
                "name": "re\u{1b}[31mview\n", "title": long, "argv": ["/bin/zsh"], "cwd": "/src",
                "cols": 197, "rows": 53,
                "foreground": {"pid": 7, "name": "vim", "cwd": "/src/yebisu"},
            }),
        )?,
        terminal("t2", json!({"argv": ["-zsh"], "cwd": "/home"}))?,
        terminal("t3", json!({"state": "finished"}))?,
    ];
    let facts = facts(&list, OWN);
    let first = facts.get("t1").ok_or("t1")?;
    assert_eq!(first.name, "re [31mview");
    assert!(first.title.len() < 500, "{}", first.title.len());
    assert_eq!(
        (first.program.as_str(), first.folder.as_str()),
        ("vim", "/src/yebisu")
    );
    assert_eq!((first.cols, first.rows), (197, 53));
    let second = facts.get("t2").ok_or("t2")?;
    assert_eq!(
        (second.program.as_str(), second.folder.as_str()),
        ("zsh", "/home")
    );
    assert!(!facts.contains_key("t3"), "a finished terminal");
    Ok(())
}

#[test]
fn a_task_is_a_title_that_says_more_than_its_program_or_folder() -> Outcome {
    for (title, task) in [
        ("✳ Herdr session names", Some("Herdr session names")),
        ("⠂ 履歴を直す", Some("履歴を直す")),
        ("claude", None),
        ("Claude Code", None),
        ("✳ Claude Code", None),
        ("~/src", None),
        ("/Users/sh1/src", None),
        ("sh1@studio: ~/src", None),
        ("node", None),
        ("", None),
    ] {
        let list = [terminal(
            "t1",
            json!({"title": title, "foreground": {"pid": 7, "name": "node"}}),
        )?];
        let facts = facts(&list, OWN);
        let fact = facts.get("t1").ok_or("t1")?;
        assert_eq!(fact.task("claude"), task, "{title}");
    }
    Ok(())
}

/// The names are published with the statuses of the same list, and gone
/// with them. A spinner in front of a title is no change to draw.
#[test]
fn facts_are_kept_and_forgotten_with_their_list() -> Outcome {
    let titled = |title: &str| terminal("t1", json!({"title": title}));
    let mut lists = vec![
        vec![titled("⠂ Fix login")?],
        vec![titled("✳ Fix login")?],
        vec![titled("✳ Fix logout")?],
    ];
    lists.reverse();
    let (backend, _wire) = crate::core_mock::recorded(false)?;
    let mailbox = StatusMailbox::default();
    let plan = PollPlan {
        source: StatusSource::Terminals(Box::new(move || lists.pop())),
        period: Duration::from_millis(1),
    };
    let mut list = plan.listing(&backend, &mailbox).ok_or("no listing")?;
    let title = || mailbox.facts().get("t1").map(|fact| fact.title.clone());
    let mut changes = Vec::new();
    for expected in ["Fix login", "Fix login", "Fix logout"] {
        let next = list().ok_or("list")?;
        changes.push(mailbox.publish(next));
        assert_eq!(title().as_deref(), Some(expected));
    }
    assert_eq!(changes, [true, false, true]);
    mailbox.clear();
    assert!(mailbox.facts().is_empty());
    Ok(())
}

/// The helpers of a space not on the screen are known from the host's own
/// listing of its spaces.
#[test]
fn another_spaces_helper_knows_its_parent() -> Outcome {
    let lists = SessionList::default();
    let output = br#"["other",["beef",[{"address":"t1","state":"live"},{"address":"t2","state":"live","parent":"beef/t1"}]]]"#;
    assert!(record_discovery(&lists, None, "test-host", Some(output))?);
    let facts = lists
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .discovery
        .facts
        .clone();
    let other = facts.get("other").ok_or("other")?;
    assert_eq!(parent(other, "t2").as_deref(), Some("t1"));
    // The same rows with another parent are drawn again.
    let output =
        br#"["other",["beef",[{"address":"t1","state":"live"},{"address":"t2","state":"live"}]]]"#;
    assert!(record_discovery(&lists, None, "test-host", Some(output))?);
    Ok(())
}

/// The listing script sends the parent; without it no helper of another
/// space could be nested.
#[test]
fn the_listing_script_sends_the_parent() {
    let keys = include_str!("../shell/herdr2_frame/discover.py")
        .lines()
        .find(|line| line.contains("terminal[k] for k in"));
    assert!(keys.is_some_and(|line| line.contains(r#""parent""#)));
}
