//! What an owner needs in an hour of gestures: going back to one that failed,
//! time left at the own pace, and a word about an attempt that cannot end.
use serde_json::{Value, json};
use yebisu_check::{
    Error,
    catalog::Catalog,
    event::{At, Event, Over, Phase, Pointer, Received, TouchPhase},
    result::{Status, failures, items},
    session::{Session, Standing, Unsettled},
};

fn catalog(gestures: Value) -> Catalog {
    let text = json!({"id": "hour", "stages": [{"id": "s", "title": "s", "setup": []}],
        "gestures": gestures});
    Catalog::parse(&text.to_string()).unwrap_or_else(|error| panic!("{error}"))
}

fn word(id: &str) -> Value {
    json!({"id": id, "stage": "s", "title": id, "steps": ["."], "seconds": 30, "claims": [
        {"items": [format!("i/{id}")], "say": id, "source": "hand",
         "checks": [{"check": "receives", "stream": id}]}]})
}

fn words() -> Session {
    Session::new(catalog(json!([word("a"), word("b"), word("c")])), 0)
}

fn got(text: &str) -> Event {
    Event::Received {
        at: At {
            host: "h1".into(),
            pane: "p1".into(),
        },
        what: Received::Text(text.into()),
        bytes: None,
        link: None,
    }
}

fn running(session: &Session) -> Option<(&str, u32)> {
    let gesture = session.gesture()?;
    Some((gesture.id.as_str(), session.attempt()))
}

fn failed(session: &Session) -> Vec<&str> {
    session.failed().iter().map(|g| g.id.as_str()).collect()
}

/// Types `text` and closes the gesture after `ms`.
fn types(session: &mut Session, text: &str, ms: u64) {
    let now = session.ms();
    session.push(got(text), now + ms / 2);
    session.due(now + ms);
    session.close(None);
}

fn saved_and_resumed(session: &Session, catalog: &Catalog) -> Session {
    let saved = session.saved().unwrap_or_else(|| panic!("finished"));
    let text = json!(saved).to_string();
    let saved = serde_json::from_str(&text).unwrap_or_else(|error| panic!("{error}"));
    Session::resume(catalog.clone(), saved).unwrap_or_else(|error| panic!("{error}"))
}

fn status(session: &Session, item: &str) -> Option<(Status, u32)> {
    let items = items(session.results());
    let found = items.iter().find(|result| result.item == item)?;
    Some((found.status, found.earlier_failures))
}

#[test]
fn a_failed_gesture_is_done_again_and_the_session_goes_on_where_it_stood() {
    let mut session = words();
    types(&mut session, "x", 1000);
    types(&mut session, "b", 1000);
    assert_eq!(failed(&session), ["a"]);
    assert_eq!(running(&session), Some(("c", 1)));
    let left = session.seconds_left();
    assert!(session.go_back("a").is_ok());
    assert_eq!(running(&session), Some(("a", 2)));
    assert!(session.is_back());
    assert_eq!(session.seconds_left(), left + 30);
    // The app may end meanwhile.
    let mut session =
        saved_and_resumed(&session, &catalog(json!([word("a"), word("b"), word("c")])));
    types(&mut session, "a", 1000);
    assert_eq!(running(&session), Some(("c", 1)));
    assert!(!session.is_back());
    assert_eq!(failed(&session), Vec::<&str>::new());
    assert_eq!(status(&session, "i/a"), Some((Status::Pass, 1)));
    types(&mut session, "c", 1000);
    assert_eq!(session.standing(), Standing::Finished);
    assert_eq!(session.results().len(), 4, "a twice, b and c once");
}

#[test]
fn what_failed_in_the_interrupted_gesture_stays() {
    let mut session = words();
    types(&mut session, "x", 1000);
    session.push(got("y"), 2000);
    assert_eq!(session.standing(), Standing::Failed);
    assert!(session.go_back("a").is_ok());
    types(&mut session, "a", 1000);
    assert_eq!(running(&session), Some(("b", 2)));
    assert_eq!(failures(session.results()).len(), 1);
    types(&mut session, "b", 1000);
    assert_eq!(status(&session, "i/b"), Some((Status::Pass, 1)));
}

/// The list at the end of the session.
#[test]
fn a_finished_session_goes_back_and_ends_again() {
    let mut session = Session::new(
        catalog(json!([word("a"), word("b"), word("c"), word("d")])),
        0,
    );
    types(&mut session, "x", 1000);
    types(&mut session, "y", 1000);
    session.end();
    assert!(session.saved().is_none());
    assert_eq!(failed(&session), ["a", "b"]);
    assert!(session.go_back("b").is_ok());
    // Straight on to the other one: the way back is the same.
    assert!(session.go_back("a").is_ok());
    assert_eq!(running(&session), Some(("a", 2)));
    types(&mut session, "a", 1000);
    assert_eq!(session.standing(), Standing::Finished);
    assert_eq!(failed(&session), ["b"]);
    let rest = session.results().iter().filter(|claim| claim.attempt == 0);
    assert_eq!(rest.count(), 1, "d was not reached, and that is said once");
}

/// The owner stopped between two gestures, or broke one off before its turn.
#[test]
fn an_end_before_the_turn_reaches_no_gesture_ahead() {
    let whys = |session: &Session| -> Vec<(String, u32, String)> {
        let claims = session.results().iter();
        claims
            .map(|claim| (claim.gesture.clone(), claim.attempt, claim.why.clone()))
            .collect()
    };
    let none = |id: &str| (id.to_owned(), 0, "not reached".to_owned());
    let mut session = words();
    types(&mut session, "a", 1000);
    session.end_ahead();
    assert_eq!(session.standing(), Standing::Finished);
    assert_eq!(whys(&session)[1..], [none("b"), none("c")]);
    session.end_ahead();
    assert_eq!(session.results().len(), 3, "once is enough");
    // An attempt before this one has its say.
    let mut session = words();
    session.push(got("x"), 100);
    session.again();
    session.end_ahead();
    assert_eq!(session.results()[0].status, Status::Fail);
    assert_eq!(whys(&session)[1..], [none("b"), none("c")]);
}

#[test]
fn nothing_goes_back_to_what_was_not_done() {
    let mut session = words();
    types(&mut session, "a", 1000);
    for id in ["b", "c", "z"] {
        assert!(
            matches!(session.go_back(id), Err(Error::NotBehind(_))),
            "{id}"
        );
    }
    assert_eq!(running(&session), Some(("b", 1)));
}

/// A repetition that showed nothing takes no failure back, and one that cannot
/// be done neither.
#[test]
fn a_repetition_without_a_result_leaves_the_failure() {
    let mut session = words();
    types(&mut session, "x", 1000);
    for reason in [None, Some("no time")] {
        assert!(session.go_back("a").is_ok());
        session.close(reason);
        assert_eq!(failed(&session), ["a"], "{reason:?}");
    }
}

#[test]
fn the_time_left_follows_the_owners_own_pace() {
    let many: Vec<Value> = (0..40).map(|at| word(&format!("g{at}"))).collect();
    let all = catalog(json!(many));
    let run = |ms: u64, done: usize| {
        let mut session = Session::new(all.clone(), 0);
        for at in 0..done {
            types(&mut session, &format!("g{at}"), ms);
        }
        session
    };
    let left = |session: &Session| session.at_own_pace(session.seconds_left());
    assert_eq!(left(&run(30_000, 10)), 900, "as planned");
    assert_eq!(left(&run(60_000, 10)), 1350, "300 + 600 for 300 + 300");
    assert_eq!(left(&run(15_000, 10)), 675);
    // One call of an hour is no pace, and a skipped gesture neither.
    let mut session = run(30_000, 1);
    types(&mut session, "g1", 3_600_000);
    assert!(left(&session) < 38 * 30 * 6 / 5, "{}", left(&session));
    let before = session.at_own_pace(1000);
    session.due(session.ms() + 600_000);
    session.close(Some("no time"));
    assert_eq!(session.at_own_pace(1000), before);
    // The time while the app was closed is none of the owner's.
    let mut resumed = saved_and_resumed(&session, &all);
    resumed.push(Event::Launch { pid: 2 }, resumed.ms() + 3_600_000);
    types(&mut resumed, "g3", 30_000);
    let paced = resumed.at_own_pace(1000);
    assert!(paced <= before, "{paced} after {before}");
}

fn asked() -> Session {
    let question = |id: &str, more: Value| {
        let mut question = json!({"id": id, "ask": id, "choices": [
            {"id": "yes", "label": "はい"}, {"id": "no", "label": "いいえ"},
            {"id": "unseen", "label": "見ていなかった"}]});
        if let (Value::Object(question), Value::Object(more)) = (&mut question, more) {
            question.extend(more);
        }
        question
    };
    let claim = |id: &str| {
        json!({"items": [format!("i/{id}")], "say": id, "source": "eye",
            "checks": [{"check": "seen", "what": {"is": "any_input"}, "times": {"at_least": 1}},
                       {"check": "answer", "question": id, "is": ["yes"], "unsure": ["unseen"]}]})
    };
    let inactive = json!({"when": {"is": "lifecycle", "phase": "inactive"},
        "holds_until": {"is": "lifecycle", "phase": "active"}});
    Session::new(
        catalog(
            json!([{"id": "g", "stage": "s", "title": "g", "steps": ["."], "seconds": 30,
            "free_input": true, "claims": [claim("plain"), claim("moment")],
            "questions": [question("plain", json!({})), question("moment", inactive)]}]),
        ),
        0,
    )
}

fn unsettled(session: &Session) -> Option<Unsettled> {
    session.unsettled(&session.standing())
}

fn turns(session: &mut Session, phase: Phase, ms: u64) {
    session.push(Event::Lifecycle { phase, utc: None }, ms);
}

fn answers(session: &mut Session, question: &str, choice: &str, ms: u64) {
    if let Err(error) = session.answer(question, choice, ms) {
        panic!("{error}");
    }
}

#[test]
fn an_answer_that_decides_nothing_is_said() {
    let mut session = asked();
    session.push(got("x"), 100);
    assert_eq!(unsettled(&session), None, "the hand is not through");
    answers(&mut session, "plain", "unseen", 200);
    assert_eq!(session.answered("plain"), Some("unseen"));
    assert_eq!(unsettled(&session), Some(Unsettled::Unseen));
    session.again();
    assert_eq!(session.answered("plain"), None);
    assert_eq!(unsettled(&session), None);
    answers(&mut session, "plain", "no", 400);
    assert_eq!(session.standing(), Standing::Failed);
    assert_eq!(unsettled(&session), None, "that is decided");
}

#[test]
fn a_moment_that_passed_without_an_answer_is_said() {
    let mut session = asked();
    session.push(got("x"), 100);
    answers(&mut session, "plain", "yes", 200);
    turns(&mut session, Phase::Inactive, 300);
    assert_eq!(unsettled(&session), None);
    turns(&mut session, Phase::Active, 400);
    assert_eq!(unsettled(&session), Some(Unsettled::Missed));
    // The next moment asks anew.
    turns(&mut session, Phase::Inactive, 500);
    assert_eq!(unsettled(&session), None);
    answers(&mut session, "moment", "yes", 600);
    turns(&mut session, Phase::Active, 700);
    assert_eq!(session.answered("moment"), Some("yes"));
    assert_eq!(session.standing(), Standing::Settled);
    assert_eq!(unsettled(&session), None);
}

#[test]
fn an_owner_who_did_it_hears_that_the_record_has_nothing_of_it() {
    let mut session = asked();
    let touch = |on| Event::Touch {
        phase: TouchPhase::Ended,
        pointer: Pointer::Finger,
        x: 1.0,
        y: 1.0,
        cell: None,
        button: None,
        on,
    };
    session.nothing_happened(100);
    session.push(touch(Some(Over::Card)), 150);
    assert_eq!(unsettled(&session), Some(Unsettled::Nothing));
    // Another try.
    session.push(touch(None), 200);
    assert_eq!(unsettled(&session), None);
}

/// A tired owner takes the button for the answer: the card must not say that the
/// record has nothing.
#[test]
fn an_owner_who_did_it_all_hears_which_answer_is_missing() {
    let mut session = asked();
    session.push(got("x"), 100);
    session.nothing_happened(200);
    assert_eq!(
        unsettled(&session),
        Some(Unsettled::Nothing),
        "the moment of the other question did not come"
    );
    turns(&mut session, Phase::Inactive, 300);
    session.nothing_happened(400);
    assert_eq!(unsettled(&session), Some(Unsettled::Unanswered));
    answers(&mut session, "moment", "yes", 500);
    assert_eq!(unsettled(&session), None);
    answers(&mut session, "plain", "yes", 600);
    assert_eq!(session.standing(), Standing::Settled);
}
