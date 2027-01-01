//! The reasons come from the judge itself, so a new wording there is noticed here.
use super::*;
use serde_json::{Value, json};
use yebisu_check::{
    catalog::Catalog,
    event::{At, Event, KeyPhase, Origin, Outcome, Received},
    result::Status,
    session::Session,
};

fn session() -> Session {
    let claim = |say: &str, checks: Value| json!({"items": ["i/1"], "say": say, "source": "hand", "checks": checks});
    let gesture = |id: &str, claims: Value| json!({"id": id, "stage": "s", "title": id, "steps": ["."], "seconds": 9, "claims": claims});
    let mut dead = claim(
        "s",
        json!([{"check": "seen", "times": {"exactly": 1},
            "what": {"is": "request", "method": "tab.create"}}]),
    );
    dead["only_if"] = json!([{"check": "seen", "times": {"at_least": 1},
        "what": {"is": "key", "chord": "cmd-t", "origin": "hardware"}}]);
    let text = json!({"id": "words", "stages": [{"id": "s", "title": "s", "setup": []}],
        "gestures": [
            gesture("type", json!([claim("s", json!([{"check": "receives", "stream": "abc"}]))])),
            gesture("dead", json!([dead]))]});
    let catalog = Catalog::parse(&text.to_string()).unwrap_or_else(|error| panic!("{error}"));
    Session::new(catalog, 0)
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

/// The reason of the last failure.
fn why(session: &Session) -> String {
    let mut claims = session.results().iter().rev();
    let failed = claims.find(|claim| claim.status == Status::Fail);
    failed.map_or_else(|| panic!("nothing failed"), |claim| claim.why.clone())
}

#[test]
fn a_reason_of_the_judge_has_words_of_the_owner() {
    const WRONG: &str = "届いたものが、求めたものと違います。";
    const SILENCE: &str = "操作のあとに起きるはずのことが、起きませんでした。";
    let told = |play: &dyn Fn(&mut Session)| {
        let mut session = session();
        play(&mut session);
        let why = why(&session);
        (plainly(&why), why)
    };
    let (words, why) = told(&|session| {
        session.push(got("abx"), 10);
        session.close(None);
    });
    assert_eq!(words, WRONG, "{why}");
    let (words, why) = told(&|session| {
        session.push(got("abc"), 10);
        session.close(None);
        session.push(got("abc"), 20);
    });
    assert!(words.contains("もう一度届きました"), "{why}");
    let (words, why) = told(&|session| {
        session.push(got("abc"), 10);
        session.hand_over();
        session.close(None);
    });
    assert!(words.contains("準備中"), "{why}");
    let (words, why) =
        told(&|session| session.again_after("the app ended while it was on the screen"));
    assert!(words.contains("自分で終了"), "{why}");
    let key = Event::Key {
        phase: KeyPhase::Down,
        chord: "cmd-t".into(),
        origin: Origin::Hardware,
        outcome: Outcome::Swallowed,
        usage: None,
        characters: None,
    };
    let (words, why) = told(&|session| {
        session.close(None);
        session.push(key.clone(), 10);
        session.nothing_happened(20);
        session.close(None);
    });
    assert_eq!(words, SILENCE, "{why}");
    // Nobody asked for a letter there.
    let (words, why) = told(&|session| {
        session.close(None);
        session.push(key.clone(), 10);
        session.push(
            Event::Request {
                host: "h1".into(),
                method: "tab.create".into(),
                target: None,
                args: Default::default(),
            },
            20,
        );
        session.push(got("t"), 30);
        session.close(None);
    });
    assert!(words.contains("頼んでいない"), "{why}");
}
