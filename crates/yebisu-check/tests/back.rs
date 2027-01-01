//! Going back to a gesture that the session has not left behind yet: each attempt
//! is made once and has a number of its own.
use serde_json::{Value, json};
use yebisu_check::{
    catalog::Catalog,
    event::{At, Event, Received},
    result::{Status, items},
    session::Session,
};

fn word(id: &str) -> Value {
    json!({"id": id, "stage": "s", "title": id, "steps": ["."], "seconds": 30, "claims": [
        {"items": [format!("i/{id}")], "say": id, "source": "hand",
         "checks": [{"check": "receives", "stream": id}]}]})
}

fn words() -> Session {
    let text = json!({"id": "back", "stages": [{"id": "s", "title": "s", "setup": []}],
        "gestures": [word("a"), word("b"), word("c")]});
    let catalog = Catalog::parse(&text.to_string()).unwrap_or_else(|error| panic!("{error}"));
    Session::new(catalog, 0)
}

fn types(session: &mut Session, text: &str) {
    let what = Received::Text(text.into());
    let at = At {
        host: "h1".into(),
        pane: "p1".into(),
    };
    let event = Event::Received {
        at,
        what,
        bytes: None,
        link: None,
    };
    session.push(event, session.ms() + 500);
}

fn running(session: &Session) -> Option<(&str, u32)> {
    let gesture = session.gesture()?;
    Some((gesture.id.as_str(), session.attempt()))
}

/// Every result as gesture, attempt and status.
fn made(session: &Session) -> Vec<(&str, u32, Status)> {
    let claims = session.results().iter();
    claims
        .map(|claim| (claim.gesture.as_str(), claim.attempt, claim.status))
        .collect()
}

/// A pause at a failed gesture lists it, and the owner takes 「やり直す」 there
/// instead of 「続きから」: both lead to the same attempt.
#[test]
fn going_back_to_the_running_gesture_begins_it_once() {
    for failed in [false, true] {
        let mut session = words();
        types(&mut session, "x");
        if !failed {
            session.again();
        }
        assert!(session.go_back("a").is_ok());
        assert_eq!(running(&session), Some(("a", 2)));
        assert!(!session.is_back(), "it is where the session stands");
        types(&mut session, "a");
        session.close(None);
        assert_eq!(running(&session), Some(("b", 1)), "and on from there");
        assert_eq!(
            made(&session),
            [("a", 1, Status::Fail), ("a", 2, Status::Pass)]
        );
    }
}

/// The same from a gesture that the session went back to.
#[test]
fn going_back_to_the_interrupted_gesture_ends_the_way_back() {
    let mut session = words();
    types(&mut session, "x");
    session.close(None);
    types(&mut session, "y");
    // `b` failed and is interrupted for `a`, and then done before it.
    assert!(session.go_back("a").is_ok());
    assert!(session.is_back());
    assert!(session.go_back("b").is_ok());
    assert_eq!(running(&session), Some(("b", 2)));
    types(&mut session, "b");
    session.close(None);
    assert_eq!(running(&session), Some(("c", 1)));
    let items = items(session.results());
    let status: Vec<Status> = items.iter().map(|item| item.status).collect();
    assert_eq!(status, [Status::Fail, Status::Pass]);
}

/// Another failure of the gesture that runs, on the way back to it.
#[test]
fn going_back_to_the_same_gesture_again_keeps_each_attempt() {
    let mut session = words();
    types(&mut session, "x");
    session.close(None);
    assert!(session.go_back("a").is_ok());
    types(&mut session, "y");
    assert!(session.go_back("a").is_ok());
    assert_eq!(running(&session), Some(("a", 3)));
    types(&mut session, "a");
    session.close(None);
    assert_eq!(running(&session), Some(("b", 1)), "where it stood");
    assert_eq!(
        made(&session),
        [
            ("a", 1, Status::Fail),
            ("a", 2, Status::Fail),
            ("a", 3, Status::Pass)
        ]
    );
}
