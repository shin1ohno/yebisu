//! `Session::rebegin`: what the app arranged before the hand's turn is the
//! state a gesture starts from and never evidence of it.
use yebisu_check::{
    catalog::Catalog,
    event::{At, Event, Received},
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
