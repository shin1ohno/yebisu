//! The demo herd as a core: its terminals, its labels and its documents.
mod demo_support;

use demo_support::{Outcome, shown};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use yebisu_parity::{
    Error,
    demo::{self, AgentState, DemoHerd, Record, Start},
};

/// `turn > herdr.seen`, herdr-app's `docs/labels.md`.
fn unread(record: &Record) -> bool {
    let seen = record.labels.get("herdr.seen").and_then(|s| s.parse().ok());
    seen.is_some_and(|seen: u64| record.turn > seen)
}

/// The leaf terminals under `value`, in order.
fn leaves(value: &Value, out: &mut Vec<String>) {
    if let Some(terminal) = value["content"]["terminal"].as_str() {
        out.push(terminal.to_owned());
    }
    for child in value["children"].as_array().into_iter().flatten() {
        leaves(child, out);
    }
}

#[test]
fn the_document_places_every_terminal_where_its_labels_say() -> Outcome {
    let herd = DemoHerd::new(0);
    let (document, version) = herd.document(demo::DOCUMENT);
    assert_eq!(version, 1);
    let mut names = Vec::new();
    let mut placed = Vec::new();
    for space in document["spaces"].as_array().ok_or("no spaces")? {
        names.push(space["name"].as_str().ok_or("no name")?);
        for tab in space["tabs"].as_array().ok_or("no tabs")? {
            assert_eq!(tab["id"], tab["root"]["id"], "the root has the tab's id");
            let mut terminals = Vec::new();
            leaves(&tab["root"], &mut terminals);
            for address in terminals {
                let labels = &herd.terminal(&address)?.labels;
                assert_eq!(
                    labels.get("herdr.space").map(String::as_str),
                    space["id"].as_str()
                );
                assert_eq!(
                    labels.get("herdr.tab").map(String::as_str),
                    tab["id"].as_str()
                );
                placed.push(address);
            }
        }
    }
    assert_eq!(names, ["studio · shop", "studio · site", "lab · sensors"]);
    placed.sort();
    let mut live: Vec<_> = herd.terminals().map(|t| t.address.clone()).collect();
    live.sort();
    assert_eq!(placed, live);
    Ok(())
}

#[test]
fn run_starts_a_shell_or_an_agent_on_either_machine() -> Outcome {
    let mut herd = DemoHerd::new(0);
    let place = BTreeMap::from([("herdr.space".to_owned(), "sp1".to_owned())]);
    let shell = herd.run(Start {
        cwd: Some("/home/demo/shop".into()),
        labels: place.clone(),
        ..Start::default()
    })?;
    assert_eq!(shell, "t4");
    let record = herd.terminal(&shell)?;
    assert_eq!((record.status.is_none(), &record.labels), (true, &place));
    assert!(shown(&herd, &shell)?.contains("help"));
    let agent = herd.run(Start {
        argv: vec!["/usr/local/bin/claude".into(), "--continue".into()],
        on: Some("lab".into()),
        ..Start::default()
    })?;
    assert_eq!(agent, "lab/t7");
    let status = herd.terminal(&agent)?.status.as_ref();
    assert_eq!(status.map(|status| status.state), Some(AgentState::Idle));
    let elsewhere = Start {
        on: Some("moon".into()),
        ..Start::default()
    };
    assert_eq!(herd.run(elsewhere), Err(Error::Missing("machine")));
    Ok(())
}

#[test]
fn run_is_bounded() -> Outcome {
    let mut herd = DemoHerd::new(0);
    let mut started = 9;
    while herd.run(Start::default()).is_ok() {
        started += 1;
        assert!(started <= demo::MAX_LIVE);
    }
    assert_eq!(started, demo::MAX_LIVE);
    let full = herd.run(Start::default());
    assert_eq!(full, Err(Error::Full("the demo herd")));
    // Ending terminals makes room, and the ended ones do not pile up.
    for _ in 0..500 {
        herd.kill("t2").or_else(|_| {
            let last = herd.terminals().rfind(|t| t.live());
            let last = last.map(|t| t.address.clone()).unwrap_or_default();
            herd.kill(&last)
        })?;
        herd.run(Start::default())?;
    }
    assert!(herd.terminals().count() <= 2 * demo::MAX_LIVE);
    let huge = Start {
        labels: BTreeMap::from([("x".into(), "y".repeat(1 << 20))]),
        ..Start::default()
    };
    herd.kill("t1")?;
    assert!(matches!(herd.run(huge), Err(Error::TooLarge { .. })));
    Ok(())
}

#[test]
fn kill_ends_the_helpers_too() -> Outcome {
    let mut herd = DemoHerd::new(0);
    herd.kill("lab/t2")?;
    for address in ["lab/t2", "lab/t3", "lab/t4"] {
        let record = herd.terminal(address)?;
        assert!(!record.live(), "{address}");
        assert_eq!(record.reason.as_deref(), Some("killed"));
        assert_eq!(record.status, None);
    }
    assert!(herd.terminal("lab/t1")?.live());
    assert_eq!(herd.kill("lab/t2"), Err(Error::NotReady("terminal")));
    assert_eq!(herd.kill("t99"), Err(Error::Missing("terminal")));
    Ok(())
}

#[test]
fn a_document_is_written_only_over_the_version_that_was_read() -> Outcome {
    let mut herd = DemoHerd::new(0);
    let mut value = herd.document(demo::DOCUMENT).0.clone();
    value["spaces"][0]["name"] = json!("買い物");
    assert_eq!(herd.set_document(demo::DOCUMENT, value.clone(), 1)?, 2);
    assert_eq!(herd.document(demo::DOCUMENT), (&value, 2));
    let stale = herd.set_document(demo::DOCUMENT, json!({}), 1);
    assert_eq!(stale, Err(Error::Conflict("document")));
    let huge = json!("x".repeat(1 << 20));
    assert!(matches!(
        herd.set_document(demo::DOCUMENT, huge, 2),
        Err(Error::TooLarge { .. })
    ));
    assert_eq!(herd.document(demo::DOCUMENT), (&value, 2));
    assert_eq!(herd.document("other"), (&Value::Null, 0));
    assert_eq!(herd.set_document("other", json!(1), 0)?, 1);
    assert_eq!(herd.set_document("other", Value::Null, 1)?, 2);
    assert!(herd.set_document("", json!(1), 0).is_err());
    for n in 0..200 {
        let _ = herd.set_document(&format!("name-{n}"), json!(n), 0);
    }
    assert_eq!(herd.document("name-199"), (&Value::Null, 0), "bounded");
    Ok(())
}

#[test]
fn labels_mark_read_and_pin() -> Outcome {
    let mut herd = DemoHerd::new(0);
    let label = |name: &str, value: &str| BTreeMap::from([(name.to_owned(), value.to_owned())]);
    herd.label("lab/t1", &label("herdr.seen", "3"))?;
    assert!(!unread(herd.terminal("lab/t1")?));
    herd.label("lab/t1", &label("herdr.pinned", "1"))?;
    let labels = &herd.terminal("lab/t1")?.labels;
    assert_eq!(labels.get("herdr.pinned").map(String::as_str), Some("1"));
    assert_eq!(labels.get("herdr.seen").map(String::as_str), Some("3"));
    herd.label("lab/t1", &label("herdr.pinned", ""))?;
    assert!(!herd.terminal("lab/t1")?.labels.contains_key("herdr.pinned"));
    let many = (0..100).map(|n| (n.to_string(), "x".into())).collect();
    assert!(herd.label("lab/t1", &many).is_err());
    Ok(())
}

#[test]
fn the_demo_has_no_switch_log_or_test_peer() -> Outcome {
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = vec![source.join("demo.rs")];
    for entry in std::fs::read_dir(source.join("demo"))? {
        files.push(entry?.path());
    }
    assert!(files.len() > 5);
    for file in files {
        let text = std::fs::read_to_string(&file)?;
        for word in [
            "YEBISU_",
            "core_mock",
            "mock_peer",
            "Documents/",
            "std::env",
        ] {
            assert!(!text.contains(word), "{word} in {}", file.display());
        }
    }
    Ok(())
}
