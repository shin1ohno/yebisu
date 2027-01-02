//! Rounds of a cycle in which a host receives something: a paste that the card asks for
//! by a word, and an image that a key pastes.
mod support;

use serde_json::{Value, json};
use support::{Tape, Want, check, kind, tape};
use yebisu_check::{
    catalog::{Catalog, Cycle},
    checks::Verdict,
    event::{Event, KeyPhase, Origin, Outcome, Received},
    session::{Session, Standing},
};

/// Paste is picked twice, each time for a text of its own.
fn session() -> Session {
    let round = |name: &str, text: &str| {
        json!({"name": name, "say": "Paste",
            "hand": {"is": "key", "chord": "cmd-v", "origin": "menu", "phase": "down"},
            "slip": {"is": "any_of", "of": [{"is": "menu", "name": "edit_bar", "picked": "Paste"},
                {"is": "key", "chord": "cmd-v", "origin": "menu", "phase": "down"}]},
            "done": {"is": "pasted", "text": text}})
    };
    let claim = |name: &str, text: &str| {
        json!({"items": [format!("i/{name}")], "say": "x", "source": "hand", "checks": [
            {"check": "in_round", "round": name, "checks": [
                {"check": "receives", "stream": format!("<paste:{text}>"), "at": "h1/p1", "releases": true}]}]})
    };
    let catalog = json!({"id": "c", "stages": [{"id": "s", "title": "s", "setup": []}],
        "gestures": [{"id": "g", "stage": "s", "title": "g", "steps": ["."], "seconds": 9,
            "cycle": {"host": "h1", "asks": [round("one", "clip-a"), round("two", "clip-b")]},
            "claims": [claim("one", "clip-a"), claim("two", "clip-b")]}]});
    let catalog = Catalog::parse(&catalog.to_string()).unwrap_or_else(|error| panic!("{error}"));
    let mut session = Session::new(catalog, 0);
    polls(&mut session, 100);
    session
}

fn polls(session: &mut Session, ms: u64) {
    let end = session.ms() + ms;
    while session.ms() < end {
        let now = session.ms() + 33;
        session.turn_cycle(true, now);
    }
}

fn feed(session: &mut Session, tape: Tape) {
    let from = session.ms();
    for event in tape.events {
        if !matches!(event.event, Event::Gesture { .. }) {
            session.push(event.event, from + event.ms);
        }
    }
}

fn picks(tape: Tape) -> Tape {
    tape.add(Event::Key {
        phase: KeyPhase::Down,
        chord: "cmd-v".into(),
        origin: Origin::Menu,
        outcome: Outcome::Command("paste".into()),
        usage: None,
        characters: None,
    })
}

fn pasted(tape: Tape, text: &str) -> Tape {
    picks(tape).got(Received::Paste(text.into()))
}

fn verdicts(session: &Session) -> Vec<&'static str> {
    let claims = session.progress().into_iter();
    let verdict = claims.map(|claim| match claim.verdict {
        Verdict::Pass => "pass",
        Verdict::Fail { .. } => "fail",
        Verdict::Pending | Verdict::Undecided { .. } => "open",
    });
    verdict.collect()
}

/// What came in the round that is still under way fails nobody: the round before it has
/// passed, and the card would say that it failed until this one is over.
#[test]
fn what_an_open_round_receives_spoils_no_other_round() {
    let mut session = session();
    feed(&mut session, pasted(tape(), "clip-a"));
    polls(&mut session, 500);
    assert_eq!(verdicts(&session), ["pass", "open"]);
    feed(&mut session, pasted(tape(), "clip-b"));
    assert_eq!(verdicts(&session), ["pass", "open"], "its rest is not over");
    assert_ne!(session.standing(), Standing::Failed);
    polls(&mut session, 500);
    assert_eq!(verdicts(&session), ["pass", "pass"]);
}

/// Once it is over the input has to be what the round asked for, and nothing else.
#[test]
fn what_a_round_did_not_ask_for_still_fails() {
    let key = |tape: Tape| tape.got_key("ctrl-v", KeyPhase::Down);
    let twice = |tape: Tape| pasted(tape, "clip-b").got(Received::Paste("clip-b".into()));
    let spoiled: [(&str, Tape); 2] = [
        ("a key beside the paste", key(pasted(tape(), "clip-b"))),
        ("two pastes", twice(tape())),
    ];
    for (what, tape) in spoiled {
        let mut session = session();
        feed(&mut session, pasted(support::tape(), "clip-a"));
        polls(&mut session, 500);
        feed(&mut session, tape);
        polls(&mut session, 500);
        assert_eq!(verdicts(&session)[1], "fail", "{what}");
    }
    // Behind the last round nobody asks for anything.
    let mut session = session();
    for text in ["clip-a", "clip-b"] {
        feed(&mut session, pasted(tape(), text));
        polls(&mut session, 500);
    }
    feed(&mut session, tape().got(Received::Paste("clip-b".into())));
    assert_eq!(verdicts(&session), ["fail", "fail"]);
}

/// A key comes instead of the paste, so the round never ends by itself. That has failed,
/// and the card goes on: it must not wait for a paste that does not come any more.
#[test]
fn another_input_than_the_round_asked_for_ends_it() {
    let chord = || picks(tape()).got_key("ctrl-v", KeyPhase::Down);
    let mut waits = session();
    feed(&mut waits, chord());
    polls(&mut waits, 3000);
    assert_eq!(verdicts(&waits), ["open", "open"]);
    polls(&mut waits, 2000);
    assert_eq!(verdicts(&waits), ["fail", "open"]);
    feed(&mut waits, pasted(tape(), "clip-b"));
    polls(&mut waits, 500);
    assert_eq!(verdicts(&waits), ["fail", "pass"]);
    // Or the owner says so at once.
    let mut said = session();
    feed(&mut said, chord());
    said.nothing_happened(said.ms() + 200);
    assert_eq!(verdicts(&said), ["fail", "open"]);
}

fn from_the_bar(tape: Tape, text: &str) -> Tape {
    let picked = Event::Menu {
        name: "edit_bar".into(),
        items: Vec::new(),
        id: None,
        ended: None,
        picked: Some("Paste".into()),
    };
    tape.add(picked).got(Received::Paste(text.into()))
}

/// A finger that trembled gets another menu with a Paste of its own, and an impatient one
/// picks twice. Neither says anything of yebisu: the round comes again, at once.
#[test]
fn a_slip_of_the_hand_brings_the_round_again() {
    let slips: [(&str, Tape); 3] = [
        ("another menu", from_the_bar(tape(), "clip-a")),
        (
            "twice",
            pasted(pasted(tape(), "clip-a").wait(200), "clip-a"),
        ),
        (
            "another menu, and then this one",
            pasted(from_the_bar(tape(), "clip-a").wait(200), "clip-a"),
        ),
    ];
    for (what, slip) in slips {
        let mut session = session();
        feed(&mut session, slip);
        assert_eq!(verdicts(&session), ["open", "open"], "{what}");
        polls(&mut session, 500);
        let asked = session.asked_round().map(|asked| (asked.step, asked.left));
        assert_eq!(asked, Some((0, 2)), "{what}");
        feed(&mut session, pasted(tape(), "clip-a"));
        polls(&mut session, 500);
        feed(&mut session, pasted(tape(), "clip-b"));
        polls(&mut session, 500);
        assert_eq!(verdicts(&session), ["pass", "pass"], "{what}");
    }
}

/// The hand picks again because the first time gave nothing. Once it comes and no slip is
/// to blame, that it came late or only then takes nothing back.
#[test]
fn a_second_try_hides_no_paste_that_was_lost() {
    let mut session = session();
    feed(&mut session, pasted(picks(tape()).wait(1200), "clip-a"));
    polls(&mut session, 1700);
    assert_eq!(verdicts(&session), ["fail", "open"]);
    feed(&mut session, pasted(tape(), "clip-b"));
    polls(&mut session, 500);
    assert_eq!(verdicts(&session), ["fail", "pass"]);
}

/// What a host gets before the slip is nobody's wish.
#[test]
fn a_slip_excuses_nothing_that_came_before_it() {
    let mut session = session();
    let leak = tape().got_text("x").wait(100);
    feed(&mut session, from_the_bar(leak, "clip-a"));
    polls(&mut session, 500);
    for text in ["clip-a", "clip-b"] {
        feed(&mut session, pasted(tape(), text));
        polls(&mut session, 500);
    }
    assert_eq!(verdicts(&session), ["fail", "fail"]);
    // Nor what the first of two picks gave.
    let mut session = self::session();
    let doubled = pasted(tape(), "clip-a").got_key("ctrl-v", KeyPhase::Down);
    feed(&mut session, pasted(doubled.wait(700), "clip-a"));
    polls(&mut session, 500);
    assert_eq!(verdicts(&session), ["fail", "open"]);
}

/// The hand was too quick, or did it once more behind the last round: nobody asked for
/// that, and nobody is to blame for it.
#[test]
fn what_the_hand_does_between_two_rounds_blames_nobody() {
    let mut session = session();
    feed(&mut session, pasted(tape(), "clip-a"));
    // The app is through with the first round, and sets the second one up.
    while session.asked_round().is_some_and(|asked| asked.ready) {
        let now = session.ms() + 33;
        session.turn_cycle(false, now);
    }
    feed(&mut session, pasted(tape(), "clip-a"));
    polls(&mut session, 100);
    for _ in 0..2 {
        feed(&mut session, pasted(tape(), "clip-b"));
        polls(&mut session, 500);
    }
    assert_eq!(verdicts(&session), ["pass", "pass"]);
}

/// The hand goes on as soon as the number is lower, so it stays while the app still
/// waits for what must not come.
#[test]
fn the_number_goes_down_when_the_round_is_over() {
    let catalog = json!({"id": "c", "stages": [{"id": "s", "title": "s", "setup": []}],
        "gestures": [{"id": "g", "stage": "s", "title": "g", "steps": ["."], "seconds": 9,
            "cycle": {"host": "h1", "rest_ms": 300, "keys": [
                {"press": "up", "gives": [{"input": "<up>"}]}, {"press": "down", "gives": [{"input": "<down>"}]}]},
            "claims": [{"items": ["i/1"], "say": "x", "source": "hand", "checks": [{"check": "key_cycle"}]}]}]});
    let catalog = Catalog::parse(&catalog.to_string()).unwrap_or_else(|error| panic!("{error}"));
    let mut session = Session::new(catalog, 0);
    let asked = |session: &Session| session.asked_round().map(|asked| (asked.sign, asked.left));
    polls(&mut session, 100);
    feed(&mut session, tape().presses("up"));
    polls(&mut session, 200);
    assert_eq!(asked(&session), Some(("↑".to_owned(), 2)));
    polls(&mut session, 200);
    assert_eq!(asked(&session), Some(("↓".to_owned(), 1)));
    feed(&mut session, tape().presses("down"));
    polls(&mut session, 200);
    assert_eq!(asked(&session), Some(("↓".to_owned(), 1)));
    polls(&mut session, 200);
    assert_eq!(asked(&session), None);
}

/// A picture that was cut or scaled on its way is another one than was copied.
#[test]
fn a_pasted_image_has_the_size_that_was_copied() {
    let cycle = |image: Value| -> Cycle {
        let mut gives = json!({"input": "<image>"});
        if !image.is_null() {
            gives["image"] = image;
        }
        let cycle = json!({"host": "h1", "keys": [{"press": "cmd-shift-v", "gives": [gives]}]});
        serde_json::from_value(cycle).unwrap_or_else(|error| panic!("{error}"))
    };
    let image = |width, height| {
        let image = Received::Image {
            bytes: 99,
            width,
            height,
        };
        tape()
            .round(0, "cmd-shift-v", false)
            .down("cmd-shift-v")
            .got(image)
            .up("cmd-shift-v")
            .wait(2000)
    };
    let all = check(json!({"check": "key_cycle"}));
    for (asked, tape, want) in [
        (json!([40, 30]), image(40, 30), Want::Pass),
        (json!([40, 30]), image(20, 15), Want::Fail),
        (json!([40, 30]), image(30, 40), Want::Fail),
        (Value::Null, image(20, 15), Want::Pass),
    ] {
        let found = tape.judge_in(&all, Some(&cycle(asked.clone())));
        assert_eq!(kind(&found), want, "{asked}: {found:?}");
    }
}
