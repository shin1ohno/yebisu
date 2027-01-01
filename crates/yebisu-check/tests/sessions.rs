//! What a session does with conditions, notes, questions of a moment, and
//! gestures nobody reached.
mod support;

use serde_json::{Value, json};
use support::{at, painted, rect};
use yebisu_check::{
    Error,
    catalog::Catalog,
    checks::Verdict,
    event::{
        At, By, Event, Field, KeyPhase, Origin, Outcome, Over, Phase, Placement, Pointer, Received,
        Rect, TouchPhase,
    },
    result::{Status, items, items_so_far},
    session::{Session, Standing},
};

fn catalog(gestures: Value) -> Catalog {
    let text = json!({"id": "test", "stages": [{"id": "s", "title": "s", "setup": []}],
        "gestures": gestures})
    .to_string();
    match Catalog::parse(&text) {
        Ok(catalog) => catalog,
        Err(error) => panic!("{error}"),
    }
}

fn gesture(id: &str, claims: &Value) -> Value {
    json!({"id": id, "stage": "s", "title": id, "steps": ["."], "seconds": 10, "claims": claims})
}

fn claim(item: &str, source: &str, only_if: Value, checks: Value) -> Value {
    json!({"items": [item], "say": item, "source": source, "only_if": only_if, "checks": checks})
}

fn word(id: &str, text: &str) -> Value {
    gesture(
        id,
        &json!([claim(
            &format!("i/{id}"),
            "hand",
            json!([]),
            json!([{"check":"receives","stream":text}])
        )]),
    )
}

fn press(chord: &str, phase: KeyPhase) -> Event {
    Event::Key {
        phase,
        chord: chord.into(),
        origin: Origin::Hardware,
        outcome: Outcome::InputMethod,
        usage: None,
        characters: None,
    }
}

fn got(text: &str) -> Event {
    Event::Received {
        at: at("h1/p1"),
        what: Received::Text(text.into()),
        bytes: None,
        link: None,
    }
}

fn keyboard(placement: Placement) -> Event {
    Event::Keyboard {
        placement,
        frame: Rect::default(),
        hardware: false,
        language: None,
    }
}

fn statuses(session: &Session) -> Vec<(&str, Status)> {
    let results = session.results().iter();
    results.map(|r| (r.say.as_str(), r.status)).collect()
}

fn pressed(chord: &str) -> Value {
    json!({"check":"seen","times":{"at_least":1},
        "what":{"is":"key","chord":chord,"phase":"up","origin":"hardware"}})
}

fn tab_asked() -> Value {
    json!({"check":"seen","what":{"is":"request","method":"tab.create"},"times":{"exactly":1}})
}

#[test]
fn a_dead_shortcut_fails_by_itself_and_at_once_when_the_owner_says_so() {
    let one = || {
        catalog(json!([gesture(
            "g",
            &json!([claim(
                "i/1",
                "hand",
                json!([pressed("cmd-t")]),
                json!([tab_asked()])
            )])
        )]))
    };
    let mut session = Session::new(one(), 0);
    session.push(press("cmd-t", KeyPhase::Down), 1000);
    session.push(press("cmd-t", KeyPhase::Up), 1100);
    session.due(5000);
    assert_eq!(session.standing(), Standing::Open);
    session.due(5101);
    assert_eq!(session.standing(), Standing::Failed);

    let mut session = Session::new(one(), 0);
    session.push(press("cmd-t", KeyPhase::Up), 1100);
    assert_eq!(session.standing(), Standing::Open);
    session.nothing_happened(1500);
    assert_eq!(session.standing(), Standing::Failed);
    session.close(None);
    let result = &session.results()[0];
    assert_eq!(result.status, Status::Fail);
    assert!(result.why.contains("tab.create"), "{}", result.why);
}

#[test]
fn an_unmet_condition_is_named_in_the_result() {
    let claims = json!([
        claim(
            "i/inactive",
            "hand",
            json!([
            {"check":"never","what":{"is":"lifecycle","phase":"background"},
                "given":{"is":"lifecycle","phase":"inactive"}}]),
            json!([{"check":"receives","stream":"a"}])
        ),
        claim(
            "i/away",
            "hand",
            json!([
            {"check":"seen","what":{"is":"lifecycle","phase":"background"},"times":{"at_least":1}}]),
            json!([{"check":"receives","stream":"a"}])
        ),
    ]);
    let mut session = Session::new(catalog(json!([gesture("g", &claims)])), 0);
    for (ms, phase) in [
        (100, Phase::Inactive),
        (200, Phase::Background),
        (900, Phase::Active),
    ] {
        session.push(Event::Lifecycle { phase, utc: None }, ms);
    }
    session.push(press("a", KeyPhase::Down), 1000);
    session.push(got("a"), 1004);
    // The one that was not given is open, so the gesture waits for the owner.
    assert_eq!(session.standing(), Standing::Open);
    assert!(matches!(
        session.progress()[0].verdict,
        Verdict::Undecided { .. }
    ));
    session.close(None);
    assert_eq!(
        statuses(&session),
        [
            ("i/inactive", Status::NotObserved),
            ("i/away", Status::Pass)
        ]
    );
    let why = &session.results()[0].why;
    assert!(
        why.contains("not given") && why.contains("background"),
        "{why}"
    );

    // The owner's own reason says more.
    let claims = json!([claim(
        "i/1",
        "hand",
        json!([pressed("a")]),
        json!([tab_asked()])
    )]);
    let mut session = Session::new(catalog(json!([gesture("g", &claims)])), 0);
    session.close(Some("no keyboard here"));
    assert_eq!(session.results()[0].status, Status::NotPossible);
    assert_eq!(session.results()[0].why, "no keyboard here");
}

#[test]
fn a_late_commit_after_a_paste_waits_for_the_owner() {
    let claims = json!([claim(
        "i/1",
        "hand",
        json!([]),
        json!([{"check":"commits_arrive_once","times":1}])
    )]);
    let mut session = Session::new(catalog(json!([gesture("g", &claims)])), 0);
    let mark = |text: &str| Event::Mark {
        field: Field::Terminal,
        text: text.into(),
        selected: None,
        accepted: true,
        at: None,
        client: None,
        retired: false,
    };
    let commit = |text: &str, composing| Event::Commit {
        field: Field::Terminal,
        text: text.into(),
        composing,
        accepted: true,
        via: None,
        client: None,
        retired: false,
    };
    session.push(mark("変換"), 100);
    session.push(
        Event::Discard {
            field: Field::Terminal,
            why: "paste".into(),
        },
        200,
    );
    session.push(commit("変換", false), 300);
    session.push(got("変換"), 304);
    session.push(mark("ねこ"), 900);
    session.push(commit("ねこ", true), 1000);
    session.push(got("ねこ"), 1004);
    session.due(20_000);
    session.close(None);
    let result = &session.results()[0];
    assert_eq!(result.status, Status::NotObserved);
    assert!(result.why.contains("dc-log-p8/p8r2-4.6"), "{}", result.why);
    assert!(result.why.contains("変換"), "{}", result.why);
}

/// Questions that are about one moment.
fn asked_when_split() -> Session {
    let split = json!({"is":"keyboard","placement":"split"});
    let mut one = gesture(
        "g",
        &json!([claim(
            "i/1",
            "eye",
            json!([{"check":"seen","what":split,"times":{"at_least":1}}]),
            json!([{"check":"answer","question":"looks","is":["halves"]},
                {"check":"receives","stream":"x"}])
        )]),
    );
    one["questions"] = json!([{"id": "looks", "ask": "?", "when": split,
        "holds_until": {"is":"any_of","of":[{"is":"keyboard","placement":"docked"},
            {"is":"keyboard","placement":"hidden"}]},
        "choices": [{"id":"halves","label":"2"}, {"id":"whole","label":"1"}]}]);
    Session::new(catalog(json!([one])), 0)
}

fn asks(session: &Session) -> usize {
    session.asked().len()
}

#[test]
fn a_question_is_asked_while_the_owner_sees_the_thing() {
    let mut session = asked_when_split();
    let too_early = session.answer("looks", "halves", 100);
    assert!(matches!(too_early, Err(Error::NotAsked(id)) if id == "looks"));
    assert_eq!(asks(&session), 0);
    session.push(keyboard(Placement::Split), 200);
    assert_eq!(asks(&session), 1);
    assert!(session.answer("looks", "halves", 900).is_ok());
    session.push(press("x", KeyPhase::Down), 1000);
    session.push(got("x"), 1004);
    assert_eq!(session.standing(), Standing::Settled);
    // It was true when it was said, and stays so for what was seen then.
    session.push(keyboard(Placement::Docked), 1500);
    assert_eq!(session.standing(), Standing::Settled);
    assert_eq!(asks(&session), 0);
    // Split once more it may look different, so the old answer is worth nothing.
    session.push(keyboard(Placement::Split), 2000);
    assert_eq!(session.standing(), Standing::Open);
    assert!(session.answer("looks", "halves", 2500).is_ok());
    assert_eq!(session.standing(), Standing::Settled);
}

#[test]
fn an_answer_about_a_keyboard_that_has_changed_since_does_not_count() {
    let mut session = asked_when_split();
    session.push(keyboard(Placement::Split), 200);
    session.push(keyboard(Placement::Docked), 900);
    let late = session.answer("looks", "halves", 1000);
    assert!(matches!(late, Err(Error::NotAsked(_))));
    session.push(press("x", KeyPhase::Down), 1100);
    session.push(got("x"), 1104);
    session.due(60_000);
    session.close(None);
    assert_eq!(statuses(&session), [("i/1", Status::NotObserved)]);
}

#[test]
fn a_note_is_in_the_result_and_in_the_items() {
    let claims = json!([claim(
        "i/first",
        "hand",
        json!([]),
        json!([
        {"check":"noted","name":"first key","what":"received",
            "given":{"is":"key","chord":"d","origin":"hardware"}}])
    )]);
    let run = |arrives: bool| {
        let mut session = Session::new(catalog(json!([gesture("g", &claims)])), 0);
        session.push(press("d", KeyPhase::Down), 1000);
        if arrives {
            session.push(got("d"), 1004);
        }
        assert!(!session.tick(1500), "before the quiet time nothing is said");
        assert!(session.tick(3000));
        session
    };
    for (arrives, value) in [(true, "d"), (false, "none")] {
        let session = run(arrives);
        let result = &session.results()[0];
        assert_eq!(result.status, Status::Pass);
        assert_eq!(result.notes.len(), 1);
        assert_eq!(result.notes[0].value, json!(value));
        assert_eq!(items(session.results())[0].notes, result.notes);
        let written = json!(result);
        assert_eq!(written["notes"][0]["name"], "first key");
    }
    // An attempt that recorded nothing notes nothing.
    let mut session = Session::new(catalog(json!([gesture("g", &claims)])), 0);
    session.close(None);
    assert!(session.results()[0].notes.is_empty());
}

#[test]
fn what_was_never_reached_has_a_result_too() {
    let mut session = Session::new(
        catalog(json!([
            word("one", "a"),
            word("two", "b"),
            word("three", "c")
        ])),
        0,
    );
    session.push(press("a", KeyPhase::Down), 100);
    session.push(got("a"), 104);
    assert!(session.tick(2000));
    assert_eq!(session.results().len(), 1, "the session goes on");
    session.end();
    assert_eq!(session.standing(), Standing::Finished);
    assert_eq!(
        statuses(&session),
        [
            ("i/one", Status::Pass),
            ("i/two", Status::NotObserved),
            ("i/three", Status::NotObserved)
        ]
    );
    assert_eq!(session.results()[1].why, "", "it was begun");
    assert_eq!(session.results()[2].why, "not reached");
    session.end();
    session.close(None);
    assert_eq!(session.results().len(), 3, "once is enough");
}

/// Half of what an item asks for is no pass.
#[test]
fn an_item_that_a_later_gesture_settles_as_well_is_open_when_that_is_not_reached() {
    let both = |id: &str, text: &str| {
        gesture(
            id,
            &json!([claim(
                "i/both",
                "hand",
                json!([]),
                json!([{"check":"receives","stream":text}])
            )]),
        )
    };
    let mut session = Session::new(
        catalog(json!([
            both("one", "a"),
            word("two", "b"),
            both("three", "c")
        ])),
        0,
    );
    session.push(press("a", KeyPhase::Down), 100);
    session.push(got("a"), 104);
    assert!(session.tick(2000));
    session.end();
    let found = items(session.results());
    let both = found.iter().find(|item| item.item == "i/both");
    assert!(
        both.is_some_and(|item| item.status == Status::NotObserved),
        "{found:?}"
    );
}

/// `results.json` of a paused session goes into the repository as well.
#[test]
fn half_of_an_item_is_no_pass_while_the_session_goes_on() {
    let mut two = word("two", "b");
    two["claims"][0]["items"] = json!(["i/one", "i/two"]);
    let catalog = catalog(json!([word("one", "a"), two]));
    let mut session = Session::new(catalog.clone(), 0);
    let standing = |session: &Session| -> Vec<(String, Status)> {
        items_so_far(&catalog, session.results())
            .into_iter()
            .map(|item| (item.item, item.status))
            .collect()
    };
    assert_eq!(standing(&session), []);
    session.push(press("a", KeyPhase::Down), 100);
    session.push(got("a"), 104);
    assert!(session.tick(3000));
    // Nobody came to `i/two` yet, so nothing is said about it.
    assert_eq!(standing(&session), [("i/one".into(), Status::NotObserved)]);
    session.push(press("b", KeyPhase::Down), 4000);
    session.push(got("b"), 4004);
    assert!(session.tick(8000));
    let passed = ["i/one", "i/two"].map(|item| (item.to_owned(), Status::Pass));
    assert_eq!(standing(&session), passed);
}

/// A session that began in the middle says so about what lies before.
#[test]
fn the_gestures_before_the_first_one_are_not_forgotten() {
    let all = || catalog(json!([word("one", "a"), word("two", "b")]));
    let mut first = Session::new(all(), 0);
    first.close(None);
    let Some(mut saved) = first.saved() else {
        panic!("it goes on")
    };
    saved.results.clear();
    let mut second = match Session::resume(all(), saved) {
        Ok(session) => session,
        Err(error) => panic!("{error}"),
    };
    second.push(press("b", KeyPhase::Down), 3000);
    second.push(got("b"), 3004);
    assert!(second.tick(6000));
    assert_eq!(
        statuses(&second),
        [("i/two", Status::Pass), ("i/one", Status::NotObserved)]
    );
}

#[test]
fn input_outside_every_part_is_stray() {
    let chord = json!({"is":"key","chord":"a","phase":"down","origin":"hardware"});
    let claims = json!([claim(
        "i/1",
        "hand",
        json!([]),
        json!([
        {"check":"during","from":chord,"until":{"is":"key","chord":"a","phase":"up","origin":"hardware"},
            "checks":[{"check":"receives","stream":"a"}]}])
    )]);
    let run = |late: Option<&str>| {
        let mut session = Session::new(catalog(json!([gesture("g", &claims)])), 0);
        session.push(press("a", KeyPhase::Down), 100);
        session.push(got("a"), 104);
        session.push(press("a", KeyPhase::Up), 180);
        if let Some(text) = late {
            session.push(got(text), 900);
        }
        session.standing()
    };
    assert_eq!(run(None), Standing::Settled);
    // The check would have said nothing about it.
    assert_eq!(run(Some("a")), Standing::Failed);
}

fn quiet_session() -> (Session, u64) {
    let mut session = Session::new(catalog(json!([word("one", "a"), word("two", "b")])), 0);
    session.push(press("a", KeyPhase::Down), 100);
    session.push(got("a"), 104);
    (session, 104)
}

/// What is painted and logged goes on without the hand; a coast does not.
#[test]
fn a_picture_does_not_hold_a_gesture_and_a_coast_does() {
    let place = || At {
        host: "h1".into(),
        pane: "p1".into(),
    };
    let passive = [
        painted("status_line", Some("h1"), Some(rect(0.0, 0.0, 9.0, 9.0))),
        Event::Frame {
            host: "h1".into(),
            generation: 1,
            columns: 80,
            rows: 24,
            kept: false,
            marks: Vec::new(),
        },
        Event::Log {
            code: "frame".into(),
            time: "t".into(),
            at_ms: 1,
        },
        Event::Touch {
            phase: TouchPhase::Began,
            pointer: Pointer::Finger,
            x: 1.0,
            y: 1.0,
            cell: None,
            button: None,
            on: Some(Over::Card),
        },
        Event::Touch {
            phase: TouchPhase::Hover,
            pointer: Pointer::Trackpad,
            x: 1.0,
            y: 1.0,
            cell: None,
            button: None,
            on: None,
        },
    ];
    for event in passive {
        let (mut session, last) = quiet_session();
        session.push(event.clone(), last + 800);
        assert!(session.tick(last + 950), "{event:?} holds the gesture");
    }
    let (mut session, last) = quiet_session();
    session.push(
        Event::Scrolled {
            at: place(),
            by: By::Host,
            lines: Some(1.0),
            top: None,
        },
        last + 800,
    );
    assert!(
        !session.tick(last + 950),
        "the rest would count for the next one"
    );
    assert!(session.tick(last + 1800));
}

/// The facts a gesture starts from, when the one before it left them behind.
#[test]
fn lasting_facts_are_known_to_the_next_gesture() {
    let given = json!({"is":"any_key","origin":"hardware"});
    let is =
        |fact: Value, value: Value| json!({"check":"is","fact":fact,"value":value,"given":given});
    let facts = json!([
        is(json!({"drawn":"edit_bar"}), json!({"text":"bar"})),
        is(json!("frame"), json!({"host":"h1","kept":false})),
        is(json!({"host_size":"h1"}), json!([80, 24])),
        is(json!({"connection":"h1"}), json!(3)),
        is(json!({"menu":"edit"}), json!({"id":7})),
        is(json!({"composition_in":"find"}), json!(["き", null])),
        is(json!("composition"), json!(["", null])),
        is(json!("keyboard"), json!("split")),
        is(json!({"screen":"mode.input_paused"}), json!(false))
    ]);
    let mut second = gesture("two", &json!([claim("i/2", "hand", json!([]), facts)]));
    second["free_input"] = json!(true);
    let mut session = Session::new(catalog(json!([word("one", "a"), second])), 0);
    let request = |method: &str, args: Value| Event::Request {
        host: "h1".into(),
        method: method.into(),
        target: None,
        args: args.as_object().cloned().unwrap_or_default(),
    };
    let mark = |field| Event::Mark {
        field,
        text: "き".into(),
        selected: None,
        accepted: true,
        at: None,
        client: None,
        retired: false,
    };
    for event in [
        painted("edit_bar", Some("bar"), Some(rect(0.0, 0.0, 9.0, 9.0))),
        Event::Frame {
            host: "h1".into(),
            generation: 1,
            columns: 80,
            rows: 24,
            kept: false,
            marks: Vec::new(),
        },
        request("attach", json!({"link": 3})),
        request("resize", json!({"columns": 80, "rows": 24})),
        request("pane.split", json!({"direction": "right"})),
        Event::Menu {
            name: "edit".into(),
            items: vec!["copy".into()],
            id: Some(7),
            picked: None,
            ended: None,
        },
        mark(Field::Find),
        mark(Field::Terminal),
        Event::Discard {
            field: Field::Terminal,
            why: "pane changed".into(),
        },
        keyboard(Placement::Split),
        Event::Screen {
            key: "mode.input_paused".into(),
            value: json!(false),
        },
    ] {
        session.push(event, 50);
    }
    session.push(press("a", KeyPhase::Down), 100);
    session.push(got("a"), 104);
    assert!(session.tick(3000));
    session.push(press("b", KeyPhase::Down), 4000);
    assert_eq!(
        session.standing(),
        Standing::Settled,
        "{:?}",
        session.progress()
    );
}
