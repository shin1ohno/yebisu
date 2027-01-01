//! The night's helper: when it writes a slot again, whose answers it
//! leaves, and the lines the check after a run reads.
use super::*;
use crate::ask::test_support::{digest_of, id, permission};

const WAIT: Duration = Duration::from_secs(10);

fn night(value: &Value) -> Night {
    Night::read(&value.to_string()).unwrap_or_else(|error| panic!("{error}"))
}

fn slot(name: &str, number: u64) -> Value {
    json!({"slot": name, "value": permission(number, "make test")})
}

fn until(what: &str, ready: impl Fn() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !ready() {
        assert!(Instant::now() < deadline, "no {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn answer(host: &Host, name: &str, answer_id: &str) {
    let (value, _) = host.doc().named(name);
    let answered = json!({"v": 2, "id": value["id"], "state": "answered",
        "answer_id": answer_id, "shown_digest": digest_of(&value), "from": "test", "answer": {"choice": "allow"}});
    host.doc().set_named(name, answered);
}

fn asks(host: &Host, name: &str) -> Value {
    host.doc().named(name).0["id"].clone()
}

#[test]
fn a_question_changes_under_a_finger_and_not_before() {
    let (first, second) = (id(1), id(2));
    let mut changed = slot("00", 2);
    changed["on_down"] = "confirm".into();
    let night = night(&json!({"slots": [slot("00", 1)], "events": [changed]}));
    let (host, watch) = (Host::default(), Watch::default());
    night
        .watched(watch.clone())
        .play(&host, Duration::from_secs(5))
        .unwrap_or_else(|error| panic!("{error}"));
    let name = ask::slot_name(0);
    // A key is no finger, and neither another card nor another button is it.
    watch.down("key", "confirm", Some(&first));
    watch.down("touch", "confirm", Some(&second));
    std::thread::sleep(Duration::from_millis(100));
    watch.down("touch", "allow", Some(&first));
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(asks(&host, &name), first);
    watch.down("touch", "confirm", Some(&first));
    until("change", || asks(&host, &name) == second);
}

#[test]
fn an_absent_helper_takes_no_answer_and_every_answer_leaves_a_line() {
    let (first, second) = (id(1), id(2));
    let mut left = slot("01", 2);
    left["helper"] = "absent".into();
    let night = night(&json!({"slots": [slot("00", 1), left],
        "blocked": [{"terminal": "t2", "status": {"app": "qa", "state": "blocked"}}]}));
    let log = std::env::temp_dir().join(format!("yebisu-deck-qa-{}", std::process::id()));
    let watch = Watch::new(Some(log.clone()), None).unwrap_or_else(|error| panic!("{error}"));
    let host = Host::default();
    night
        .watched(watch)
        .play(&host, Duration::from_secs(5))
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(
        host.doc()
            .status("t2")
            .map(|status| status["state"].clone()),
        Some("blocked".into())
    );
    let (taken, absent) = (ask::slot_name(0), ask::slot_name(1));
    let lines = || {
        let text = std::fs::read_to_string(&log).unwrap_or_default();
        let lines = text.lines();
        lines
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .collect::<Vec<_>>()
    };
    answer(&host, &absent, "left");
    // The helper reads the slots in their order, so two answers written at
    // once can be noted in either.
    until("first line", || lines().len() == 1);
    answer(&host, &taken, "taken");
    until("receipt", || {
        host.doc().named(&taken).0["state"] == "applied"
    });
    assert_eq!(host.doc().named(&absent).0["state"], "answered");
    until("lines", || lines().len() == 2);
    for (line, id) in lines().iter().zip([&second, &first]) {
        assert_eq!((&line["kind"], &line["id"]), (&"answer".into(), &json!(id)));
        assert_eq!(line["asked_digest"], line["shown_digest"], "{line}");
        assert_eq!(line["choice"], "allow");
    }
    let _ = std::fs::remove_file(&log);
}

#[test]
fn a_question_written_again_is_the_one_an_answer_is_compared_with() {
    let mut decided = slot("00", 1);
    decided["helper"] = "terminal".into();
    let night = night(&json!({"slots": [decided]}));
    let log = std::env::temp_dir().join(format!("yebisu-deck-qa-again-{}", std::process::id()));
    let watch = Watch::new(Some(log.clone()), None).unwrap_or_else(|error| panic!("{error}"));
    let host = Host::default();
    night
        .watched(watch)
        .play(&host, Duration::from_secs(5))
        .unwrap_or_else(|error| panic!("{error}"));
    let name = ask::slot_name(0);
    // As the deck does to stop an answer of an earlier run.
    let (open, _) = host.doc().named(&name);
    let version = host.doc().set_named(&name, open);
    std::thread::sleep(Duration::from_millis(500));
    answer(&host, &name, "mine");
    until("the terminal's decision", || {
        host.doc().named(&name).0["state"] == "superseded"
    });
    assert_eq!(host.doc().named(&name).0["why"], "terminal");
    let line = || {
        let text = std::fs::read_to_string(&log).unwrap_or_default();
        serde_json::from_str::<Value>(text.lines().next()?).ok()
    };
    until("line", || line().is_some());
    assert_eq!(
        line().map(|line| line["asked_version"].clone()),
        Some(version.into())
    );
    let _ = std::fs::remove_file(&log);
}

#[test]
fn an_event_says_when_it_is_due() {
    let when = |value: Value| When::read(&value);
    assert_eq!(when(json!({})), When::Answers(0));
    assert_eq!(when(json!({"after_answers": 3})), When::Answers(3));
    assert_eq!(when(json!({"on_down": true})), When::Finger(None));
    let shown = When::Shown(Duration::from_millis(1500));
    assert_eq!(when(json!({"after_shown_ms": 1500})), shown);
    let watch = Watch::default();
    assert!(When::Answers(3).due(3, "", &watch) && !When::Answers(3).due(2, "", &watch));
    assert!(!shown.due(9, "a", &watch));
}
