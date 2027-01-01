//! Gestures the app does alone: they end by themselves, with whatever was
//! found, and what was measured goes into the result.
use serde_json::{Value, json};
use yebisu_check::{
    catalog::Catalog,
    event::{Event, Placement, Rect},
    result::{ClaimResult, Status, items},
    session::{Session, Standing},
};

fn catalog(alone: bool, checks: &[Value]) -> yebisu_check::Result<Catalog> {
    let claims = checks.iter().enumerate().map(|(number, check)| {
        json!({"items": [format!("a/{number}")], "say": "x", "source": "auto", "checks": [check]})
    });
    let gesture = json!({"id": "g", "stage": "s", "title": "g", "steps": ["x"], "seconds": 20,
        "alone": alone, "claims": claims.collect::<Vec<_>>()});
    let next = json!({"id": "next", "stage": "s", "title": "n", "steps": ["x"], "seconds": 5,
        "claims": [{"items": ["n/1"], "say": "x", "source": "hand",
            "checks": [{"check": "seen", "what": {"is": "any_input"}, "times": {"at_least": 1}}]}]});
    let text = json!({"id": "c", "stages": [{"id": "s", "title": "s", "setup": []}],
        "gestures": [gesture, next]});
    Catalog::parse(&text.to_string())
}

fn session(alone: bool, checks: &[Value]) -> Session {
    Session::new(
        catalog(alone, checks).unwrap_or_else(|error| panic!("{error}")),
        0,
    )
}

fn auto(name: &str, ok: bool, open: bool) -> Event {
    Event::Auto {
        name: name.into(),
        ok,
        detail: format!("found {name}"),
        open,
    }
}

fn named(name: &str) -> Value {
    json!({"check": "auto", "name": name})
}

fn statuses(session: &Session) -> Vec<Status> {
    session.results().iter().map(|claim| claim.status).collect()
}

#[test]
fn it_ends_by_itself_with_whatever_was_found() {
    let mut session = session(true, &[named("one"), named("two"), named("three")]);
    session.push(auto("one", true, false), 100);
    session.push(auto("two", false, false), 110);
    assert!(!session.tick(5000), "one check has not answered");
    session.push(auto("three", false, true), 6000);
    assert_eq!(session.standing(), Standing::Failed);
    assert!(!session.tick(6500), "the quiet time is not over");
    assert!(session.tick(7000));
    assert_eq!(
        statuses(&session),
        [Status::Pass, Status::Fail, Status::NotObserved],
        "nothing to judge is no failure and no pass"
    );
    let [passed, failed, open] = session.results() else {
        panic!("three claims")
    };
    let note = |claim: &ClaimResult| claim.notes.first().map(|note| note.value.clone());
    assert_eq!(note(passed), Some(json!("found one")), "what it measured");
    assert_eq!(items(session.results())[0].notes, passed.notes);
    assert!(failed.notes.is_empty() && open.notes.is_empty());
    assert_eq!(
        (failed.why.as_str(), open.why.as_str()),
        ("found two", "found three")
    );
}

/// The owner has to see that, and decides what becomes of it.
#[test]
fn a_gesture_that_is_not_alone_waits_with_its_failure() {
    let mut session = session(false, &[named("one")]);
    session.push(auto("one", false, false), 100);
    assert!(!session.tick(60_000));
    session.push(auto("one", true, false), 60_100);
    assert!(session.tick(62_000));
}

/// A check that never answers holds nobody up for longer than was planned.
#[test]
fn its_time_is_over_at_the_planned_end() {
    let mut session = session(true, &[named("one"), named("two")]);
    session.push(auto("one", true, false), 100);
    assert!(!session.tick(29_900));
    assert!(session.tick(30_000));
    assert_eq!(statuses(&session), [Status::Pass, Status::NotObserved]);
}

/// Another check may change its mind while the picture still moves.
#[test]
fn a_check_of_the_record_is_final_at_the_end_only() {
    let language = json!({"check": "is", "fact": "language", "value": "ja-JP",
        "given": {"is": "keyboard"}});
    let keyboard = |language: &str| Event::Keyboard {
        placement: Placement::Docked,
        frame: Rect::default(),
        hardware: false,
        language: Some(language.into()),
    };
    let mut one = session(true, std::slice::from_ref(&language));
    one.push(keyboard("en-US"), 100);
    assert!(!one.tick(2500), "it may still come right");
    one.push(keyboard("ja-JP"), 2600);
    assert!(one.tick(4000));
    assert_eq!(statuses(&one), [Status::Pass]);
    let mut other = session(true, &[language]);
    other.push(keyboard("en-US"), 100);
    assert!(
        !other.tick(29_000),
        "silence failed it, and its time is not over"
    );
    assert!(other.tick(30_000));
    assert_eq!(statuses(&other), [Status::Fail]);
}

#[test]
fn nothing_of_the_owners_runs_alone() {
    let refused = |change: fn(&mut Value)| {
        let mut text = serde_json::to_value(
            catalog(true, &[named("one")]).unwrap_or_else(|error| panic!("{error}")),
        )
        .unwrap_or_else(|error| panic!("{error}"));
        change(&mut text["gestures"][0]);
        Catalog::parse(&text.to_string())
            .err()
            .map(|error| error.to_string())
    };
    assert_eq!(refused(|_| {}), None);
    let hand = refused(|gesture| {
        gesture["claims"][0]["source"] = json!("hand");
        gesture["claims"][0]["checks"] =
            json!([{"check": "seen", "what": {"is": "any_input"}, "times": {"at_least": 1}}]);
    });
    assert!(hand.is_some_and(|why| why.contains("needs the owner")));
    let long = refused(|gesture| gesture["seconds"] = json!(600));
    assert!(long.is_some_and(|why| why.contains("too long")));
}
