//! The owner answers the telephone in the middle of a gesture. yebisu drops marked
//! text when it leaves the screen, which is no failure of what the gesture is about.
use serde_json::{Value, json};
use yebisu_check::{
    catalog::Catalog,
    event::{Event, Field, Phase},
    result::Status,
    session::{Session, Standing, Unsettled},
};

/// A composition that has to stay marked. `more` is a check besides.
fn session(more: Option<Value>) -> Session {
    let checks: Vec<Value> = [json!({"check": "stays_marked", "field": "terminal"})]
        .into_iter()
        .chain(more)
        .collect();
    let text = json!({"id": "away", "stages": [{"id": "s", "title": "s", "setup": []}],
        "gestures": [{"id": "g", "stage": "s", "title": "g", "steps": ["."], "seconds": 9,
            "claims": [{"items": ["i/1"], "say": "s", "source": "hand", "checks": checks}]}]});
    let catalog = Catalog::parse(&text.to_string()).unwrap_or_else(|error| panic!("{error}"));
    let mut session = Session::new(catalog, 0);
    session.push(
        Event::Mark {
            field: Field::Terminal,
            text: "に".into(),
            selected: None,
            accepted: true,
            at: None,
            client: None,
            retired: false,
        },
        10,
    );
    session
}

fn dropped() -> Event {
    Event::Discard {
        field: Field::Terminal,
        why: "disconnected".into(),
    }
}

fn turns(phase: Phase) -> Event {
    Event::Lifecycle { phase, utc: None }
}

#[test]
fn text_that_leaving_the_screen_dropped_fails_nothing() {
    let mut session = session(None);
    for event in [
        turns(Phase::Inactive),
        dropped(),
        turns(Phase::Background),
        turns(Phase::Active),
    ] {
        session.push(event, 20);
    }
    let standing = session.standing();
    assert_eq!(standing, Standing::Open);
    assert_eq!(session.unsettled(&standing), Some(Unsettled::Left));
    session.again();
    assert_eq!(session.results()[0].status, Status::NotObserved);
    assert_eq!(session.results()[0].why, "the app had left the screen");
    let standing = session.standing();
    assert_eq!(session.unsettled(&standing), None, "a new attempt");
}

#[test]
fn text_that_was_dropped_on_the_screen_fails_as_ever() {
    for before in [vec![], vec![turns(Phase::Inactive), turns(Phase::Active)]] {
        let mut session = session(None);
        for event in before {
            session.push(event, 20);
        }
        session.push(dropped(), 30);
        session.push(turns(Phase::Inactive), 40);
        assert_eq!(session.standing(), Standing::Failed);
    }
}

/// A gesture that asks for the Home Screen is about just that.
#[test]
fn a_gesture_about_leaving_is_judged_on_it() {
    let away = json!({"check": "seen", "times": {"at_least": 1},
        "what": {"is": "lifecycle", "phase": "inactive"}});
    let mut session = session(Some(away));
    session.push(turns(Phase::Inactive), 20);
    session.push(dropped(), 20);
    assert_eq!(session.standing(), Standing::Failed);
}
