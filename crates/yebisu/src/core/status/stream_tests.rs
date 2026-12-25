//! One event at a time: what the list says after it, without asking again.
use super::*;
use crate::shell::herdr2_frame::CoreStatus;
use serde_json::{Value, json};

fn record(address: &str, fields: Value) -> Terminal {
    let mut value = json!({"address": address, "state": "live", "pid": 7, "argv": ["zsh"],
        "status": {"app": "claude", "state": "working"},
        "foreground": {"pid": 9, "name": "claude", "argv": ["claude"]}});
    if let (Some(all), Value::Object(fields)) = (value.as_object_mut(), fields) {
        all.extend(fields);
    }
    serde_json::from_value(value).unwrap_or_else(|error| panic!("terminal: {error}"))
}

/// One line of the core's stream, as the client reads it.
fn heard(address: &str, kind: &str, data: &Value) -> TerminalChange {
    let line = json!({"method": "event", "params":
        {"seq": 1, "type": kind, "terminal": address, "data": data}});
    let notice = sheprd_core_client::event::parse(line.to_string().as_bytes());
    match notice {
        Ok(Some(Notice::Event(event))) => event.change,
        other => panic!("{kind}: {other:?}"),
    }
}

/// The agents that `t1`, a working Claude, and the event leave.
fn after(address: &str, kind: &str, data: &Value) -> (bool, Vec<String>) {
    let mailbox = StatusMailbox::default();
    let mut records = vec![record("t1", json!({}))];
    let told = apply(&mut records, address.into(), heard(address, kind, data));
    let row = |entry: CoreStatus| {
        let status = entry.status.as_ref()?;
        let (app, title) = (&status.app, &status.title);
        Some(format!(
            "{} {app} {:?} {title}",
            entry.address, status.state
        ))
    };
    let rows = mailbox.note_now(&records).into_iter().filter_map(row);
    (told, rows.collect())
}

#[test]
fn each_event_changes_what_it_is_about_and_nothing_else() {
    let shell = json!({"pid": 7, "name": "zsh", "argv": ["-zsh"]});
    let other = json!({"address": "t2", "state": "live",
        "status": {"app": "codex", "state": "idle"}});
    let restarted = json!({"address": "t1", "state": "live", "argv": ["zsh"]});
    let labels = json!({"labels": {"herdr.name": "Fix CI"}});
    let ended = json!({"reason": "exited"});
    let working = "t1 claude Working ";
    for (address, kind, data, told, rows) in [
        ("t1", "foreground", &shell, true, &[][..]),
        ("t1", "finished", &ended, true, &[]),
        ("t1", "removed", &json!({}), true, &[]),
        ("t1", "restarted", &restarted, true, &[]),
        ("t1", "labels", &labels, true, &["t1 claude Working Fix CI"]),
        ("t1", "lost", &ended, true, &[working]),
        ("t2", "created", &other, true, &[working, "t2 codex Idle "]),
        (
            "t1",
            "size",
            &json!({"cols": 9, "rows": 9}),
            true,
            &[working],
        ),
        // Of a terminal that was never listed.
        ("t9", "status", &json!({"status": null}), false, &[working]),
        ("t9", "finished", &ended, false, &[working]),
    ] {
        let rows = rows.iter().map(|row| (*row).to_owned()).collect::<Vec<_>>();
        assert_eq!(after(address, kind, data), (told, rows), "{address} {kind}");
    }
}

/// A lost terminal has no process that is known.
#[test]
fn a_lost_terminal_names_no_process() {
    let mut records = vec![record("t1", json!({}))];
    let lost = heard("t1", "lost", &json!({}));
    assert!(apply(&mut records, "t1".into(), lost));
    assert_eq!(
        (records[0].pid, records[0].foreground.is_none()),
        (None, true)
    );
}

#[test]
fn a_flood_of_new_terminals_is_bounded() {
    let mut records = Vec::new();
    for at in 0..MOST + 50 {
        let address = format!("t{at}");
        let change = TerminalChange::Created(Box::new(record(&address, json!({}))));
        apply(&mut records, address, change);
    }
    assert_eq!(records.len(), MOST);
    // Those that are known are still kept up to date.
    let gone = heard("t3", "removed", &json!({}));
    assert!(apply(&mut records, "t3".into(), gone));
    assert_eq!(records.len(), MOST - 1);
}
