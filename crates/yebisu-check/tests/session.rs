//! How a session advances: closing, repeating, relaunching, late input.
mod support;

use serde_json::{Value, json};
use support::at;
use yebisu_check::{
    Error,
    catalog::{Act, Catalog},
    checks::Verdict,
    event::{Event, Field, KeyPhase, Origin, Outcome, Received, Stamped},
    result::Status,
    session::{Saved, Session, Standing},
};

fn catalog(gestures: Value) -> Catalog {
    let text = json!({
        "id": "test",
        "stages": [{"id": "s", "title": "s", "setup": []}],
        "gestures": gestures,
    })
    .to_string();
    match Catalog::parse(&text) {
        Ok(catalog) => catalog,
        Err(error) => panic!("{error}"),
    }
}

fn gesture(id: &str, checks: Value) -> Value {
    json!({
        "id": id, "stage": "s", "title": id, "steps": ["."], "seconds": 10,
        "claims": [{"items": [format!("i/{id}")], "say": id, "source": "hand", "checks": checks}],
    })
}

fn types(id: &str, stream: &str) -> Value {
    gesture(
        id,
        json!([{"check": "receives", "stream": stream, "at": "h1/p1"}]),
    )
}

/// A session of three gestures that ask for a word each.
fn words() -> Session {
    Session::new(
        catalog(json!([
            types("one", "neko"),
            types("two", "inu"),
            types("three", "tori")
        ])),
        0,
    )
}

fn got(text: &str) -> Event {
    Event::Received {
        at: at("h1/p1"),
        what: Received::Text(text.into()),
        bytes: None,
        link: None,
    }
}

/// The hand types a word and the host gets it; returns the time after it.
fn type_word(session: &mut Session, word: &str, mut ms: u64) -> u64 {
    for letter in word.chars() {
        ms += 100;
        session.push(press(&letter.to_string()), ms);
        session.push(got(&letter.to_string()), ms + 4);
    }
    ms + 4
}

fn press(chord: &str) -> Event {
    Event::Key {
        phase: KeyPhase::Down,
        chord: chord.into(),
        origin: Origin::Hardware,
        outcome: Outcome::InputMethod,
        characters: None,
        usage: None,
    }
}

fn mark(text: &str) -> Event {
    Event::Mark {
        field: Field::Terminal,
        text: text.into(),
        selected: None,
        accepted: true,
        at: None,
        client: None,
        retired: false,
    }
}

fn running(session: &Session) -> &str {
    session.gesture().map_or("none", |gesture| &gesture.id)
}

fn statuses(session: &Session) -> Vec<(&str, u32, Status)> {
    session
        .results()
        .iter()
        .map(|result| (result.gesture.as_str(), result.attempt, result.status))
        .collect()
}

fn ok<T>(result: yebisu_check::Result<T>) -> T {
    match result {
        Ok(value) => value,
        Err(error) => panic!("{error}"),
    }
}

#[test]
fn a_gesture_closes_only_after_its_quiet_time() {
    let mut session = words();
    assert_eq!(session.standing(), Standing::Open);
    let end = type_word(&mut session, "neko", 1000);
    assert_eq!(session.standing(), Standing::Settled);
    assert!(!session.tick(end + 499));
    // The drawing goes on without the hand and does not hold the gesture.
    session.push(Event::Stall { ms: 40 }, end + 499);
    assert!(session.tick(end + 500));
    assert_eq!(running(&session), "two");
    assert_eq!(statuses(&session), [("one", 1, Status::Pass)]);
    assert_eq!(session.position(), (1, 3));
    assert_eq!(session.seconds_left(), 20);
}

#[test]
fn input_during_the_quiet_time_starts_it_again_or_fails_the_gesture() {
    let mut session = words();
    let end = type_word(&mut session, "neko", 0);
    session.push(press("shift"), end + 800);
    assert!(!session.tick(end + 1000));
    // The last letter once more, late.
    session.push(got("o"), end + 1500);
    assert_eq!(session.standing(), Standing::Failed);
    assert!(!session.tick(end + 9000), "a failure waits for the owner");
}

#[test]
fn input_after_the_end_fails_the_gesture_it_belongs_to() {
    let mut session = words();
    let end = type_word(&mut session, "neko", 0);
    assert!(session.tick(end + 900));
    let late = session.push(got("ko"), end + 1400);
    assert_eq!(
        statuses(&session),
        [("one", 1, Status::Pass), ("one", 1, Status::Fail)]
    );
    assert_eq!(session.results()[1].at, [late.seq]);
    // It is not the running gesture's, which can still pass.
    let end = type_word(&mut session, "inu", end + 2000);
    assert!(session.tick(end + 900));
    assert_eq!(statuses(&session).last(), Some(&("two", 1, Status::Pass)));
}

/// A late receipt says nothing about what the owner saw or pressed.
/// Nothing is left to run, but the last gesture can still turn out wrong.
#[test]
fn a_finished_session_stays_finished_and_still_sees_late_input() {
    let mut session = Session::new(catalog(json!([types("one", "neko")])), 0);
    let end = type_word(&mut session, "neko", 0);
    assert!(session.tick(end + 900));
    session.close(None);
    session.again();
    assert_eq!(session.standing(), Standing::Finished);
    assert_eq!(session.position(), (1, 1));
    assert_eq!(statuses(&session), [("one", 1, Status::Pass)]);
    session.push(got("neko"), end + 1500);
    assert_eq!(
        statuses(&session),
        [("one", 1, Status::Pass), ("one", 1, Status::Fail)]
    );
}

#[test]
fn late_input_fails_only_the_claims_about_input() {
    let pressed = json!(
        {"check": "seen", "what": {"is": "any_key", "origin": "hardware"}, "times": {"at_least": 4}});
    let mut one = gesture(
        "one",
        json!([pressed, {"check": "receives", "stream": "neko", "at": "h1/p1"}]),
    );
    let Some(claims) = one["claims"].as_array_mut() else {
        panic!("no claims")
    };
    claims.push(json!({"items": ["i/key"], "say": "key", "source": "hand", "checks": [pressed]}));
    claims.push(
        json!({"items": ["i/not"], "say": "not", "source": "hand", "checks": [
        {"check": "receives", "stream": "neko", "at": "h1/p1"},
        {"check": "seen", "what": {"is": "relaunched"}, "times": {"at_least": 1}}]}),
    );
    let mut session = Session::new(catalog(json!([one, types("two", "inu")])), 0);
    let end = type_word(&mut session, "neko", 0);
    session.close(None);
    session.push(got("o"), end + 1400);
    session.push(got("k"), end + 1500);
    let results: Vec<(&str, Status)> = session
        .results()
        .iter()
        .map(|result| (result.say.as_str(), result.status))
        .collect();
    assert_eq!(
        results,
        [
            ("one", Status::Pass),
            ("key", Status::Pass),
            ("not", Status::NotObserved),
            ("one", Status::Fail)
        ]
    );
}

#[test]
fn input_nobody_can_place_fails_the_running_gesture() {
    let mut session = words();
    let end = type_word(&mut session, "neko", 0);
    assert!(session.tick(end + 900));
    session.push(got("q"), end + 1400);
    assert_eq!(session.standing(), Standing::Failed);
    assert_eq!(statuses(&session), [("one", 1, Status::Pass)]);
}

#[test]
fn late_input_after_the_hand_began_fails_the_running_gesture() {
    let mut session = words();
    let end = type_word(&mut session, "neko", 0);
    assert!(session.tick(end + 900));
    let end = type_word(&mut session, "in", end + 1000);
    session.push(got("neko"), end + 50);
    assert_eq!(session.standing(), Standing::Failed);
}

#[test]
fn repeating_keeps_the_failed_attempt() {
    let mut session = words();
    let end = type_word(&mut session, "nneko", 0);
    assert_eq!(session.standing(), Standing::Failed);
    session.again();
    assert_eq!((running(&session), session.attempt()), ("one", 2));
    assert_eq!(session.standing(), Standing::Open);
    let end = type_word(&mut session, "neko", end + 1000);
    assert!(session.tick(end + 900));
    assert_eq!(
        statuses(&session),
        [("one", 1, Status::Fail), ("one", 2, Status::Pass)]
    );
    let why = &session.results()[0].why;
    assert!(why.contains("nneko"), "{why}");
}

#[test]
fn what_cannot_be_done_is_not_a_pass_and_keeps_a_failure() {
    let mut session = words();
    session.close(Some("no keyboard"));
    let end = type_word(&mut session, "x", 1000);
    session.close(Some("no keyboard"));
    session.close(None);
    assert_eq!(
        statuses(&session),
        [
            ("one", 1, Status::NotPossible),
            ("two", 1, Status::Fail),
            ("three", 1, Status::NotObserved)
        ]
    );
    assert_eq!(session.results()[0].why, "no keyboard");
    assert_eq!(session.standing(), Standing::Finished);
    assert_eq!(session.saved(), None);
    assert!(!session.tick(end + 9000));
    assert!(matches!(
        session.answer("q", "a", end),
        Err(Error::Finished)
    ));
}

/// Two gestures: the second one only asks what the owner saw.
fn with_question() -> Session {
    let mut asks = gesture(
        "eye",
        json!([
            {"check": "seen", "what": {"is": "any_key", "origin": "hardware"}, "times": {"at_least": 1}},
            {"check": "answer", "question": "q", "is": ["a"]}
        ]),
    );
    asks["claims"][0]["source"] = json!("eye");
    asks["questions"] = json!([{"id": "q", "ask": "?", "choices": [
        {"id": "a", "label": "a"}, {"id": "b", "label": "b"}]}]);
    Session::new(catalog(json!([types("one", "neko"), asks])), 0)
}

#[test]
fn stray_input_spoils_a_gesture_that_judges_none() {
    let mut session = with_question();
    let end = type_word(&mut session, "neko", 0);
    assert!(session.tick(end + 900));
    session.push(press("x"), end + 1000);
    ok(session.answer("q", "a", end + 1200));
    assert_eq!(session.standing(), Standing::Settled);
    session.push(got("x"), end + 1300);
    assert_eq!(session.standing(), Standing::Failed);
}

#[test]
fn stray_input_next_to_a_check_that_reads_other_input_is_found() {
    let silent = json!([
        {"check": "receives_nothing", "given": {"is": "host", "did": "popup"}},
        {"check": "commits_arrive_once", "times": 1}
    ]);
    let mut session = Session::new(catalog(json!([gesture("one", silent)])), 0);
    session.push(mark("字"), 100);
    session.push(
        Event::Commit {
            field: Field::Terminal,
            text: "字".into(),
            composing: true,
            accepted: true,
            client: None,
            retired: false,
            via: None,
        },
        200,
    );
    session.push(got("字"), 210);
    // Before the popup, where the first check does not look.
    session.push(
        Event::Received {
            at: at("h1/p1"),
            what: Received::Key {
                chord: "enter".into(),
                phase: KeyPhase::Down,
            },
            bytes: None,
            link: None,
        },
        300,
    );
    session.push(
        Event::Host {
            host: "h1".into(),
            did: "popup".into(),
            spot: None,
        },
        400,
    );
    assert_eq!(session.standing(), Standing::Failed);
}

/// A program that did not ask for key releases must not get one, whichever
/// check judges the rest of the input.
#[test]
fn a_release_nobody_asked_for_spoils_the_gesture() {
    let release = |chord: &str| Event::Received {
        at: at("h1/p1"),
        what: Received::Key {
            chord: chord.into(),
            phase: KeyPhase::Up,
        },
        bytes: None,
        link: None,
    };
    let checks = [
        json!({"check": "receives", "stream": "a", "at": "h1/p1"}),
        json!({"check": "each_press_once", "min": 1}),
        json!({"check": "text_once", "text": "a"}),
    ];
    for check in checks {
        for key in ["a", "enter", "ctrl-c"] {
            let mut session = Session::new(catalog(json!([gesture("one", json!([check]))])), 0);
            session.push(press("a"), 100);
            session.push(
                Event::Commit {
                    field: Field::Terminal,
                    text: "a".into(),
                    composing: false,
                    accepted: true,
                    client: None,
                    retired: false,
                    via: None,
                },
                101,
            );
            session.push(got("a"), 105);
            assert_eq!(session.standing(), Standing::Settled, "{check}");
            session.push(release(key), 200);
            assert_eq!(session.standing(), Standing::Failed, "{check}: {key}");
        }
    }
}

/// A host that asked for every key gets letters as keys: they count as the
/// text that the checks compare, and other keys do not.
#[test]
fn letters_that_come_as_keys_are_judged_like_text() {
    let key = |chord: &str| Event::Received {
        at: at("h1/p1"),
        what: Received::Key {
            chord: chord.into(),
            phase: KeyPhase::Down,
        },
        bytes: None,
        link: None,
    };
    let confirmed = json!([{"check": "commits_arrive_once", "times": 1}]);
    let held = json!([{"check": "repeats_until_release", "chord": "Ctrl-G", "min": 1}]);
    let gestures = json!([gesture("commit", confirmed), gesture("hold", held)]);
    let mut session = Session::new(catalog(gestures), 0);
    session.push(mark("a"), 100);
    session.push(
        Event::Commit {
            field: Field::Terminal,
            text: "a".into(),
            composing: true,
            accepted: true,
            client: None,
            retired: false,
            via: None,
        },
        200,
    );
    session.push(key("a"), 210);
    assert_eq!(session.standing(), Standing::Settled);
    session.close(None);
    let hold = |phase| Event::Key {
        phase,
        chord: "ctrl-g".into(),
        origin: Origin::Hardware,
        outcome: Outcome::Terminal,
        characters: None,
        usage: None,
    };
    session.push(hold(KeyPhase::Down), 1000);
    session.push(key("ctrl-g"), 1005);
    session.push(hold(KeyPhase::Repeat), 1500);
    session.push(
        Event::Received {
            at: at("h1/p1"),
            what: Received::Key {
                chord: "ctrl-g".into(),
                phase: KeyPhase::Repeat,
            },
            bytes: None,
            link: None,
        },
        1505,
    );
    session.push(hold(KeyPhase::Up), 1600);
    assert_eq!(session.standing(), Standing::Settled);
    // Control was let go first, so the host names the key without it.
    session.push(
        Event::Received {
            at: at("h1/p1"),
            what: Received::Key {
                chord: "g".into(),
                phase: KeyPhase::Up,
            },
            bytes: None,
            link: None,
        },
        1605,
    );
    assert_eq!(session.standing(), Standing::Settled);
    // The same key without Control is another input.
    session.push(key("g"), 1700);
    assert_eq!(session.standing(), Standing::Failed);
}

#[test]
fn only_offered_answers_are_taken() {
    let mut session = with_question();
    assert!(matches!(
        session.answer("q", "a", 1),
        Err(Error::UnknownQuestion(_))
    ));
    session.close(None);
    assert!(matches!(
        session.answer("q", "c", 1),
        Err(Error::UnknownChoice { .. })
    ));
    ok(session.answer("q", "b", 1));
}

fn with_cues() -> Catalog {
    let mut one = types("one", "neko");
    one["cues"] = json!([
        {"when": {"is": "marked"}, "after_ms": 500,
            "act": {"do": "focus_pane", "host": "h1", "pane": "p2"}},
        {"when": {"is": "host", "did": "focus_pane p2"},
            "act": {"do": "popup", "host": "h1", "show": true}}
    ]);
    catalog(json!([one, types("two", "inu")]))
}

fn focus() -> Act {
    Act::FocusPane {
        host: "h1".into(),
        pane: "p2".into(),
    }
}

#[test]
fn a_cue_fires_once_an_attempt_and_waits_its_time() {
    let mut session = Session::new(with_cues(), 0);
    assert_eq!(session.due(5000), []);
    session.push(mark("ね"), 6000);
    assert_eq!(session.due(6499), []);
    assert_eq!(session.due(6500), [focus()]);
    session.push(mark("ねこ"), 7000);
    assert_eq!(session.due(9000), []);
    session.again();
    assert_eq!(session.due(9500), [], "the new attempt has no mark");
    session.push(mark("ね"), 10_000);
    assert_eq!(session.due(10_500), [focus()]);
}

/// The app is killed in the middle of a gesture and started again.
fn relaunch(session: &Session, catalog: Catalog) -> Session {
    let Some(saved) = session.saved() else {
        panic!("nothing to save")
    };
    let text = ok(serde_json::to_string(&saved).map_err(Error::from));
    let saved: Saved = ok(serde_json::from_str(&text).map_err(Error::from));
    ok(Session::resume(catalog, saved))
}

#[test]
fn a_relaunch_goes_on_in_the_middle_of_a_gesture() {
    let mut session = Session::new(with_cues(), 0);
    session.push(Event::Launch { pid: 7 }, 10);
    session.push(mark("ね"), 1000);
    assert_eq!(session.due(1500), [focus()]);
    let end = type_word(&mut session, "ne", 2000);

    let mut session = relaunch(&session, with_cues());
    assert_eq!((running(&session), session.attempt()), ("one", 1));
    // The new process has a clock of its own.
    let base = session.ms();
    assert_eq!(base, end);
    session.push(Event::Launch { pid: 8 }, base + 20);
    assert_eq!(
        session.due(base + 9000),
        [],
        "the cue fired before the relaunch"
    );
    let end = type_word(&mut session, "ko", base + 9000);
    assert_eq!(session.standing(), Standing::Settled);
    assert!(!session.tick(end + 100));
    assert!(session.tick(end + 900));
    assert_eq!(statuses(&session), [("one", 1, Status::Pass)]);
}

#[test]
fn a_relaunch_that_loses_the_first_half_of_the_input_does_not_pass() {
    let mut session = words();
    type_word(&mut session, "ne", 0);
    let mut session = relaunch(&session, words().catalog().clone());
    let ms = session.ms();
    type_word(&mut session, "neko", ms);
    assert_eq!(session.standing(), Standing::Failed);
}

#[test]
fn a_relaunch_is_seen_by_the_gesture_that_asks_for_it() {
    let relaunched = json!([{"check": "seen",
        "what": {"is": "relaunched"}, "times": {"exactly": 1}}]);
    let catalog = catalog(json!([types("one", "neko"), gesture("quit", relaunched)]));
    let mut session = Session::new(catalog.clone(), 0);
    session.push(Event::Launch { pid: 7 }, 10);
    let end = type_word(&mut session, "neko", 100);
    assert!(session.tick(end + 900));
    assert_eq!(
        session.standing(),
        Standing::Open,
        "the first launch is none"
    );
    let mut session = relaunch(&session, catalog);
    let ms = session.ms();
    session.push(Event::Launch { pid: 8 }, ms + 10);
    assert_eq!(session.standing(), Standing::Settled);
}

#[test]
fn a_session_of_another_catalog_is_refused() {
    let Some(saved) = words().saved() else {
        panic!("nothing to save")
    };
    let mut other = words().catalog().clone();
    other.id = "other".into();
    assert!(matches!(
        Session::resume(other, saved.clone()),
        Err(Error::OtherCatalog { .. })
    ));
    let fewer = words().catalog().select(|gesture| gesture.id != "one");
    assert!(matches!(
        Session::resume(fewer, saved),
        Err(Error::Catalog(_))
    ));
}

#[test]
fn lost_events_leave_a_gesture_open_and_its_state_unknown() {
    let kept = json!([
        {"check": "kept", "fact": "rows", "across": {"is": "keyboard", "placement": "floating"}}
    ]);
    let catalog = catalog(json!([types("one", "neko"), gesture("two", kept)]));
    let window = |rows| Event::Geometry {
        width: 1000.0,
        height: 700.0,
        columns: 80,
        rows,
        terminal: support::AREA,
        cell: None,
        screen: None,
    };
    let floating = || Event::Keyboard {
        placement: yebisu_check::event::Placement::Floating,
        frame: Default::default(),
        hardware: false,
        language: None,
    };
    let mut session = Session::new(catalog, 0);
    session.push(window(40), 1);
    let end = type_word(&mut session, "neko", 0);
    assert!(!session.has_hole());
    session.push(Event::Lost { count: 3 }, end);
    assert!(session.has_hole());
    assert_eq!(session.standing(), Standing::Open);
    assert!(!session.tick(end + 9000));
    session.close(None);
    assert_eq!(statuses(&session), [("one", 1, Status::NotObserved)]);
    // The rows may have changed among the lost events.
    session.push(floating(), end + 9100);
    assert_eq!(session.standing(), Standing::Open);
    session.push(window(40), end + 9200);
    assert_eq!(session.standing(), Standing::Open);
}

/// What the app writes to `events.jsonl` reads back without a gap, late input
/// and the session's own events included.
#[test]
fn the_written_record_has_no_gap() {
    let mut session = words();
    let mut file: Vec<Stamped> = session.began().cloned().into_iter().collect();
    file.push(session.push(press("n"), 10));
    file.push(session.push(got("n"), 14));
    session.again();
    file.extend(session.began().cloned());
    for letter in ["n", "e", "k", "o"] {
        file.push(session.push(press(letter), 100));
        file.push(session.push(got(letter), 104));
    }
    assert!(session.tick(2000));
    file.extend(session.began().cloned());
    file.push(session.push(got("o"), 2100));
    session.close(None);
    file.extend(session.began().cloned());
    session.close(None);
    assert_eq!(session.began(), None);
    let lines: Vec<String> = file.iter().map(|event| json!(event).to_string()).collect();
    let read = ok(yebisu_check::event::parse_record(&lines.join("\n")));
    assert_eq!(read, file);
    let gestures = read
        .iter()
        .filter(|event| matches!(event.event, Event::Gesture { .. }));
    assert_eq!(gestures.count(), 4);
}

#[test]
fn progress_names_every_claim_with_its_verdict() {
    let mut session = words();
    type_word(&mut session, "ne", 0);
    let progress = session.progress();
    assert_eq!(progress.len(), 1);
    assert_eq!(progress[0].say, "one");
    assert_eq!(progress[0].verdict, Verdict::Pending);
}

/// It is as short as the claims allow: what a host receives later fails the gesture
/// anyhow, and anything else that must not come has to be waited for.
#[test]
fn the_quiet_time_depends_on_what_the_claims_say() {
    let quiet = |checks: Value, more: &str| {
        let text = format!(
            r#"{{"id":"g","title":"g","steps":["."],"seconds":5,"claims":[
            {{"items":["i/1"],"say":"x","source":"hand","checks":{checks}}}]{more}}}"#
        );
        let gesture: yebisu_check::catalog::Gesture =
            serde_json::from_str(&text).unwrap_or_else(|error| panic!("{text}: {error}"));
        gesture.quiet()
    };
    let typed = serde_json::json!({"check":"receives","stream":"a"});
    let pressed = serde_json::json!({"is":"any_key","origin":"hardware"});
    let never = serde_json::json!({"check":"never","what":{"is":"rotated"},"given":pressed});
    for (checks, more, ms) in [
        (serde_json::json!([typed]), "", 500),
        (serde_json::json!([typed, never]), "", 900),
        (
            serde_json::json!([{"check":"during","from":pressed,"checks":[never]}]),
            "",
            900,
        ),
        (
            serde_json::json!([typed, never]),
            r#","quiet_ms":1500"#,
            1500,
        ),
        (
            serde_json::json!([{"check":"auto","name":"a"}]),
            r#","alone":true"#,
            0,
        ),
        (
            serde_json::json!([{"check":"key_cycle"}]),
            r#","cycle":{"host":"h1","keys":[{"press":"a","gives":[{"input":"a"}]}]}"#,
            1000,
        ),
    ] {
        assert_eq!(quiet(checks.clone(), more), ms, "{checks}{more}");
    }
}
