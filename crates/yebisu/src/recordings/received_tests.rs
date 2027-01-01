use super::*;
use crate::recordings::test_support::{ok, some, uid};
use serde_json::json;
use yebisu_recall::report::{By, Fact, Outcome, Why};

fn row(facts: &Value) -> Value {
    json!({
        "outcome": "waits", "uid": uid(1), "task": "t", "named_by": "title", "terminal": "n0",
        "from": 1, "until": 2, "facts": facts,
    })
}

fn statement(fact: &Value, by: &str) -> Value {
    let place = json!({"uid": uid(1), "at": 2, "seq": 3});
    json!({"fact": fact, "evidence": {"place": place, "quote": "", "by": by}})
}

/// What recorders before 2027 send has none of the lists.
#[test]
fn a_report_of_an_older_recorder_reads() {
    let said = statement(&json!({"is": "done"}), "status");
    let report = some(read(json!({
        "version": 1, "from": 1, "to": 9, "counts": {"terminals": 1, "waits": 1},
        "rows": [row(&json!([said]))],
    })));
    assert_eq!((report.rows.len(), report.counts.waits), (1, 1));
    assert_eq!(report.beside, Beside::default());
}

#[test]
fn a_report_of_a_newer_recorder_reads_as_far_as_it_is_known() {
    let facts = json!([
        statement(&json!({"is": "dreamt", "of": ["sheep"]}), "telepathy"),
        statement(&json!({"is": "exited", "code": 1, "where": "moon"}), "git"),
    ]);
    let gap = |cause: Value| {
        json!({
            "cause": cause, "from": 1, "to": 2, "stretches": 1, "ms": 1, "lines": null, "uids": [],
        })
    };
    let mut strange = row(&facts);
    strange["outcome"] = json!("sleepwalks");
    let wait = json!({
        "uid": uid(1), "from": 1, "to": 2, "kind": "riddle", "said": "why",
        "evidence": {"place": {"uid": uid(1), "at": 2, "seq": 3}, "quote": "", "by": "record"},
    });
    let report = some(read(json!({
        "version": 7, "from": 1, "to": 9, "moods": [{"uid": uid(1)}],
        "rows": [row(&facts), strange],
        "missing": [gap(json!("solar_wind")), gap(json!({"much": 1})), gap(json!("screens_only"))],
        "unread": [{"folder": "/a", "why": "haunted"}],
        "answered": [wait],
        // This one has another shape by now: the others are read all the same.
        "repositories": {"/a": []},
    })));
    assert_eq!(report.rows[0].facts[0].fact, Fact::Other);
    assert_eq!(report.rows[0].facts[0].evidence.by, By::Other);
    assert_eq!(report.rows[0].facts[1].evidence.by, By::Git);
    assert_eq!(report.rows[1].outcome, Outcome::Other);
    let causes: Vec<GapCause> = report.missing.iter().map(|one| one.cause).collect();
    let unknown = GapCause::Unexplained;
    assert_eq!(causes, [unknown, unknown, GapCause::ScreensOnly]);
    assert_eq!(report.beside.unread[0].why, Why::Unreadable);
    assert_eq!(report.beside.answered[0].kind.as_deref(), Some("riddle"));
    assert!(report.beside.repositories.is_empty());
    // What is kept has nothing that this version cannot search for a terminal.
    assert!(!ok(serde_json::to_string(&report)).contains("moods"));
}

#[test]
fn what_is_no_report_is_none() {
    for json in [json!(null), json!({"rows": 3}), json!("x")] {
        assert!(read(json.clone()).is_none(), "{json}");
    }
    assert!(from_slice(b"{").is_none());
}
