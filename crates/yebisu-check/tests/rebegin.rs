//! `Session::rebegin`, `hand_over` and `void`: what the app arranged before the
//! hand's turn is the state a gesture starts from and never evidence of it.
use yebisu_check::{
    catalog::Catalog,
    event::{At, Event, KeyPhase, Received},
    result::Status,
    session::{Session, Standing},
};

const CATALOG: &str = r#"{"id": "t", "stages": [{"id": "s", "title": "s", "setup": []}],
 "gestures": [{"id": "g", "stage": "s", "title": "g", "steps": ["x"], "seconds": 1,
  "claims": [
   {"items": ["a"], "say": "typed", "source": "hand", "checks": [{"check": "receives", "stream": "x"}]},
   {"items": ["b"], "say": "again", "source": "hand",
    "checks": [{"check": "seen", "what": {"is": "relaunched"}, "times": {"at_least": 1}}]}]}]}"#;

fn typed() -> Event {
    Event::Received {
        at: At {
            host: "h1".into(),
            pane: "p1".into(),
        },
        what: Received::Text("x".into()),
        bytes: None,
        link: None,
    }
}

#[test]
fn what_came_before_the_turn_is_state_and_not_evidence() {
    let catalog = Catalog::parse(CATALOG).unwrap_or_else(|error| panic!("{error}"));
    let mut session = Session::new(catalog, 0);
    session.push(Event::Launch { pid: 1 }, 1);
    session.push(typed(), 2);
    session.rebegin();
    assert_eq!(session.attempt(), 1, "the same attempt");
    assert_eq!(session.standing(), Standing::Open);
    assert!(
        session.results().is_empty(),
        "no result of a turn that was none"
    );

    // The first launch is known, so the next one is a relaunch.
    session.push(typed(), 3);
    assert_eq!(session.standing(), Standing::Open);
    session.push(Event::Launch { pid: 2 }, 4);
    assert_eq!(session.standing(), Standing::Settled);
    session.close(None);
    let range = session.results()[0].events;
    assert_eq!(range, (4, 6), "from the second beginning on");
}

fn started() -> Session {
    let catalog = Catalog::parse(CATALOG).unwrap_or_else(|error| panic!("{error}"));
    let mut session = Session::new(catalog, 0);
    session.push(Event::Launch { pid: 1 }, 1);
    session
}

fn statuses(session: &Session) -> Vec<Status> {
    session
        .results()
        .iter()
        .map(|result| result.status)
        .collect()
}

fn received(what: Received) -> Event {
    Event::Received {
        at: At {
            host: "h1".into(),
            pane: "p1".into(),
        },
        what,
        bytes: None,
        link: None,
    }
}

#[test]
fn input_that_came_during_the_arranging_fails_the_attempt() {
    let mut late = session_after_arranging([typed()]);
    assert_eq!(late.standing(), Standing::Failed, "nobody asked for it");
    // The claims it could have passed, and those it has nothing to do with.
    late.push(Event::Launch { pid: 2 }, 9);
    late.push(typed(), 10);
    late.again();
    assert_eq!(statuses(&late), [Status::Fail, Status::Fail]);
    assert_eq!(late.results()[0].at, [3], "the event that shows it");
    assert_eq!(late.standing(), Standing::Open, "the next attempt is clean");

    // What a terminal answers by itself, and the end of an older key press.
    let quiet = session_after_arranging([
        received(Received::Raw("1b5b49".into())),
        received(Received::Key {
            chord: "enter".into(),
            phase: KeyPhase::Up,
        }),
    ]);
    assert_eq!(quiet.standing(), Standing::Open);
}

fn session_after_arranging(events: impl IntoIterator<Item = Event>) -> Session {
    let mut session = started();
    for event in events {
        session.push(event, 2);
    }
    session.hand_over();
    session
}

#[test]
fn early_input_is_still_known_after_a_relaunch() {
    let session = session_after_arranging([typed()]);
    let saved = session.saved().unwrap_or_else(|| panic!("no state"));
    let session =
        Session::resume(session.catalog().clone(), saved).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(session.standing(), Standing::Failed);
}

#[test]
fn an_attempt_the_app_could_not_arrange_passes_nothing() {
    // Before the owner's turn: neither a pass nor a failure.
    let mut session = started();
    session.push(typed(), 2);
    session.void(false);
    session.push(received(Received::Text("wrong".into())), 3);
    assert_eq!(session.standing(), Standing::Open);
    session.close(Some("not arranged"));
    assert_eq!(
        statuses(&session),
        [Status::NotPossible, Status::NotPossible]
    );

    // Inside it: what had passed is open again, and nothing fails later.
    let mut session = started();
    session.push(typed(), 2);
    session.push(Event::Launch { pid: 2 }, 3);
    assert_eq!(session.standing(), Standing::Settled);
    session.void(true);
    session.push(received(Received::Text("wrong".into())), 4);
    assert_eq!(session.standing(), Standing::Open);
    session.close(Some("not arranged"));
    assert_eq!(
        statuses(&session),
        [Status::NotPossible, Status::NotPossible]
    );

    // A failure from before stays one.
    let mut session = started();
    session.push(received(Received::Text("wrong".into())), 2);
    session.push(Event::Launch { pid: 2 }, 3);
    session.void(true);
    assert_eq!(session.standing(), Standing::Failed);
    session.again();
    assert_eq!(statuses(&session), [Status::Fail, Status::NotObserved]);
    session.push(typed(), 5);
    session.push(Event::Launch { pid: 3 }, 6);
    assert_eq!(
        session.standing(),
        Standing::Settled,
        "a new attempt counts"
    );
}

#[test]
fn an_attempt_the_app_ended_by_itself_is_a_failure_of_its_open_claims() {
    let mut session = started();
    session.push(typed(), 2);
    session.again_after("the app ended");
    assert_eq!(statuses(&session), [Status::Pass, Status::Fail]);
    assert_eq!(session.results()[1].why, "the app ended");
    assert_eq!(session.attempt(), 2);
    assert_eq!(session.standing(), Standing::Open);
}
