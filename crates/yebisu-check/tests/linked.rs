//! Gestures that know of each other: what one keeps for a later one, one that goes on
//! where another ended, and the rounds of a cycle as a session turns them.
mod support;

use serde_json::{Value, json};
use support::tape;
use yebisu_check::{
    catalog::{Act, Catalog},
    checks::Verdict,
    event::{Event, KeyPhase, LinkState, Placement},
    result::{Status, items, left_open},
    session::{Session, Standing, signs},
};

fn parse(gestures: Value) -> Result<Catalog, String> {
    let catalog = json!({"id": "c", "stages": [{"id": "s", "title": "s", "setup": []}],
        "gestures": gestures});
    Catalog::parse(&catalog.to_string()).map_err(|error| error.to_string())
}

fn catalog(gestures: Value) -> Catalog {
    parse(gestures).unwrap_or_else(|error| panic!("{error}"))
}

fn receives(text: &str) -> Value {
    json!({"check": "receives", "stream": text})
}

/// The first gesture asks what the keyboard looks like; the second is only about one
/// in two halves, and compares the terminal with the size from before.
fn halves() -> Value {
    json!([
        {"id": "look", "stage": "s", "title": "g", "steps": ["."], "seconds": 5,
            "questions": [{"id": "shape", "ask": "?", "choices": [
                {"id": "one", "label": "1"}, {"id": "two", "label": "2"}]}],
            "claims": [
                {"items": ["i/1"], "say": "x", "source": "eye", "checks": [
                    {"check": "seen", "what": {"is": "keyboard", "placement": "split"}, "times": {"at_least": 1}},
                    {"check": "answer", "question": "shape", "is": ["two"]}]},
                {"items": ["i/2"], "say": "y", "source": "hand", "checks": [receives("a")]}],
            "keeps": [
                {"name": "shape", "what": {"question": "shape"}, "until": {"is": "any_of", "of": [
                    {"is": "keyboard", "placement": "docked"}, {"is": "keyboard", "placement": "hidden"}]}},
                {"name": "size", "what": {"fact": "size"}, "at": {"is": "keyboard", "placement": "split"}},
                {"name": "typed", "what": {"item": "i/2"}}]},
        {"id": "use", "stage": "s", "title": "g", "steps": ["."], "seconds": 5, "claims": [
            {"items": ["i/3"], "say": "z", "source": "hand",
                "only_if": [
                    {"check": "is", "fact": {"kept": "look/shape"}, "value": "two", "given": {"is": "start"}},
                    {"check": "is", "fact": {"kept": "look/typed"}, "value": "pass", "given": {"is": "start"}}],
                "checks": [receives("b"),
                    {"check": "is", "fact": "size", "same_as": {"kept": "look/size"},
                        "given": {"is": "any_key", "origin": "hardware"}}]}]}
    ])
}

fn feed(session: &mut Session, tape: support::Tape) {
    let from = session.ms();
    for event in tape.events {
        if !matches!(event.event, Event::Gesture { .. }) {
            session.push(event.event, from + event.ms);
        }
    }
}

fn answer(session: &mut Session, choice: &str) {
    let ms = session.ms() + 100;
    let answered = session.answer("shape", choice, ms);
    assert!(answered.is_ok(), "{answered:?}");
}

/// The app is closed and opened again.
fn reopened(session: Session) -> Session {
    let text = serde_json::to_string(&session.saved()).unwrap_or_else(|e| panic!("{e}"));
    let saved = serde_json::from_str(&text).unwrap_or_else(|error| panic!("{error}"));
    Session::resume(session.catalog().clone(), saved).unwrap_or_else(|error| panic!("{error}"))
}

fn first(rows: u16, choice: &str) -> Session {
    let mut session = Session::new(catalog(halves()), 0);
    let size = |rows| tape().window(744.0, 1133.0, rows);
    feed(
        &mut session,
        size(rows)
            .keyboard(Placement::Split)
            .window(744.0, 1133.0, 20)
            .types("a"),
    );
    answer(&mut session, choice);
    session
}

fn verdict(session: &Session) -> Verdict {
    session.progress()[0].verdict.clone()
}

#[test]
fn a_later_gesture_knows_what_an_earlier_one_left() {
    let mut session = first(40, "two");
    assert!(session.tick(session.ms() + 1000));
    let mut session = reopened(session);
    feed(&mut session, tape().window(744.0, 1133.0, 40).types("b"));
    assert_eq!(
        verdict(&session),
        Verdict::Pass,
        "the size from before the keyboard"
    );
    // The size it had at the end of the gesture is another.
    let mut session = first(40, "two");
    session.close(None);
    feed(&mut session, tape().window(744.0, 1133.0, 20).types("b"));
    assert_ne!(verdict(&session), Verdict::Pass);
}

#[test]
fn what_was_not_so_then_is_no_condition_now() {
    let open = |session: &mut Session| {
        if session.gesture().is_some() {
            feed(session, tape().window(744.0, 1133.0, 40).types("b"));
            assert!(
                matches!(verdict(session), Verdict::Undecided { .. }),
                "{:?}",
                verdict(session)
            );
            session.close(None);
        }
        assert_eq!(unseen(session), Some(Status::NotObserved));
    };
    // Another answer, and a claim that failed with it.
    let mut session = first(40, "one");
    session.close(None);
    open(&mut session);
    // Nobody did the gesture before it.
    let mut session = Session::new(catalog(halves()), 0);
    session.close(Some("今日は時間がない"));
    open(&mut session);
    // The keyboard was docked in between, in the later gesture or in the earlier one.
    for placement in [Placement::Docked, Placement::Hidden] {
        let mut session = first(40, "two");
        session.close(None);
        feed(
            &mut session,
            tape().keyboard(placement).keyboard(Placement::Split),
        );
        open(&mut session);
        let mut session = first(40, "two");
        feed(
            &mut session,
            tape().keyboard(placement).keyboard(Placement::Split),
        );
        session.close(None);
        open(&mut session);
    }
    // Another change of the keyboard is none of these.
    let mut session = first(40, "two");
    session.close(None);
    feed(
        &mut session,
        tape()
            .keyboard(Placement::Split)
            .window(744.0, 1133.0, 40)
            .types("b"),
    );
    assert_eq!(verdict(&session), Verdict::Pass);
}

/// How the item of the second gesture went.
fn unseen(session: &Session) -> Option<Status> {
    let items = items(session.results());
    let mine = items.iter().find(|item| item.item == "i/3");
    mine.map(|item| item.status)
}

/// The last attempt counts, and one that the app could not arrange leaves nothing.
#[test]
fn only_the_last_attempt_is_kept() {
    let mut session = first(40, "two");
    session.close(None);
    let went_back = session.go_back("look");
    assert!(went_back.is_ok(), "{went_back:?}");
    feed(&mut session, tape().keyboard(Placement::Split).types("a"));
    answer(&mut session, "one");
    session.close(None);
    feed(&mut session, tape().window(744.0, 1133.0, 40).types("b"));
    assert!(matches!(verdict(&session), Verdict::Undecided { .. }));
    let mut session = first(40, "two");
    session.void(true);
    session.close(None);
    assert_eq!(unseen(&session), Some(Status::NotObserved));
}

/// The item has passed, and a later attempt that shows nothing does not take that back.
/// What rests on it must not ask for more, or nobody could settle it any more.
#[test]
fn an_attempt_that_shows_nothing_takes_nothing_back() {
    for skipped in [Some("今日は時間がない"), None] {
        let mut session = first(40, "two");
        session.again();
        session.close(skipped);
        assert_eq!(items(session.results())[0].status, Status::Pass);
        feed(&mut session, tape().window(744.0, 1133.0, 40).types("b"));
        assert_eq!(verdict(&session), Verdict::Pass, "{skipped:?}");
    }
    // The owner gives up although all of it was there: the results keep the pass as well.
    let mut session = first(40, "two");
    session.close(Some("今日は時間がない"));
    assert_eq!(items(session.results())[0].status, Status::Pass);
    feed(&mut session, tape().window(744.0, 1133.0, 40).types("b"));
    assert_eq!(verdict(&session), Verdict::Pass);
}

/// The card closes by itself when only such a claim is open: nothing that the hand could
/// still do settles it now.
#[test]
fn a_claim_that_waits_for_an_earlier_gesture_holds_no_card_open() {
    let mut all = halves();
    let free = json!({"items": ["i/4"], "say": "free", "source": "hand",
        "checks": [{"check": "receives", "stream": "b"}]});
    let claims = all[1]["claims"].as_array_mut();
    claims.unwrap_or_else(|| panic!("no claims")).push(free);
    let mut session = Session::new(catalog(all), 0);
    session.close(Some("今日は時間がない"));
    feed(&mut session, tape().window(744.0, 1133.0, 40));
    assert_eq!(session.standing(), Standing::Open);
    feed(&mut session, tape().types("b"));
    assert_eq!(session.standing(), Standing::Settled);
    session.close(None);
    assert_eq!(unseen(&session), Some(Status::NotObserved));
    let results = items(session.results());
    let free = results.iter().find(|item| item.item == "i/4");
    assert_eq!(free.map(|item| item.status), Some(Status::Pass));
}

/// The first gesture was skipped, so the second could say nothing. Both are done again from
/// the last page.
#[test]
fn what_is_kept_late_counts_for_a_gesture_done_again() {
    let mut session = Session::new(catalog(halves()), 0);
    session.close(Some("今日は時間がない"));
    feed(&mut session, tape().window(744.0, 1133.0, 40).types("b"));
    session.close(None);
    assert_eq!(session.standing(), Standing::Finished);
    let went_back = session.go_back("look");
    assert!(went_back.is_ok(), "{went_back:?}");
    let tape_of = tape()
        .window(744.0, 1133.0, 40)
        .keyboard(Placement::Split)
        .window(744.0, 1133.0, 20)
        .types("a");
    feed(&mut session, tape_of);
    answer(&mut session, "two");
    session.close(None);
    assert_eq!(session.standing(), Standing::Finished);
    let went_back = session.go_back("use");
    assert!(went_back.is_ok(), "{went_back:?}");
    feed(&mut session, tape().window(744.0, 1133.0, 40).types("b"));
    assert_eq!(verdict(&session), Verdict::Pass);
}

#[test]
fn a_catalog_says_only_what_was_kept_before() {
    let with = |change: &dyn Fn(&mut Value)| {
        let mut gestures = halves();
        change(&mut gestures);
        parse(gestures)
    };
    assert!(with(&|_| {}).is_ok());
    type Change<'a> = (&'a str, &'a dyn Fn(&mut Value));
    let refused: [Change<'_>; 7] = [
        ("no gesture before it keeps look/other", &|all| {
            all[1]["claims"][0]["only_if"][0]["fact"] = json!({"kept": "look/other"});
        }),
        ("no gesture before it keeps look/shape", &|all| {
            all.as_array_mut()
                .into_iter()
                .for_each(|all| all.swap(0, 1));
        }),
        // What yebisu did then is no condition: nobody would say that it was wrong.
        ("rests on look/size", &|all| {
            all[1]["claims"][0]["only_if"][0] = json!({"check": "is",
                "fact": {"kept": "look/size"}, "value": [1, 1], "given": {"is": "start"}});
        }),
        ("keeps shape, which it does not have", &|all| {
            all[0]["keeps"][0]["what"] = json!({"question": "other"});
        }),
        ("twice or without a name", &|all| {
            all[0]["keeps"][1]["name"] = json!("shape");
        }),
        ("only a fact has one", &|all| {
            all[0]["keeps"][0]["at"] = json!({"is": "rotated"});
        }),
        ("ends with more than one event", &|all| {
            all[0]["keeps"][0]["until"] = json!({"is": "nth", "n": 2, "of": {"is": "rotated"}});
        }),
    ];
    for (why, change) in refused {
        match with(change) {
            Ok(_) => panic!("{why}: accepted"),
            Err(error) => assert!(error.contains(why), "{why}: {error}"),
        }
    }
}

#[test]
fn a_gesture_goes_on_only_behind_one_of_the_hand() {
    let gesture = |id: &str, more: Value| {
        let mut gesture = json!({"id": id, "stage": "s", "title": "g", "steps": ["."], "seconds": 5,
            "claims": [{"items": [id], "say": "x", "source": "hand", "checks": [receives("a")]}]});
        for (name, value) in more.as_object().into_iter().flatten() {
            gesture[name] = value.clone();
        }
        gesture
    };
    let goes_on = || gesture("i/2", json!({"goes_on": true}));
    assert!(parse(json!([gesture("i/1", json!({})), goes_on()])).is_ok());
    assert!(parse(json!([goes_on()])).is_err());
    let alone = gesture(
        "i/1",
        json!({"alone": true, "claims": [{"items": ["i/1"], "say": "x", "source": "auto",
            "checks": [{"check": "auto", "name": "a"}]}]}),
    );
    assert!(parse(json!([alone, goes_on()])).is_err());
}

/// An item that gestures settle together has passed only when every one of them has,
/// whatever the order and the repeats.
#[test]
fn an_item_of_several_gestures_needs_all_of_them() {
    let gesture = |id: &str| {
        json!({"id": id, "stage": "s", "title": "g", "steps": ["."], "seconds": 5,
            "claims": [{"items": ["both"], "say": "x", "source": "hand", "checks": [receives("a")]}]})
    };
    let gestures = json!([gesture("g1"), gesture("g2")]);
    let play = |steps: &[(&str, bool)]| {
        let mut session = Session::new(catalog(gestures.clone()), 0);
        for (id, good) in steps {
            if session.gesture().is_none_or(|gesture| gesture.id != *id) {
                let went = session.go_back(id);
                assert!(went.is_ok(), "{went:?}");
            }
            let tape = tape().wait(100);
            feed(
                &mut session,
                if *good {
                    tape.types("a")
                } else {
                    tape.types("b")
                },
            );
            session.close(None);
        }
        let results = items(session.results());
        results
            .iter()
            .find(|item| item.item == "both")
            .map(|item| item.status)
    };
    for (steps, status) in [
        (&[("g1", true), ("g2", true)][..], Status::Pass),
        (&[("g1", false), ("g2", true)], Status::Fail),
        (&[("g1", true), ("g2", false)], Status::Fail),
        (&[("g1", false), ("g2", true), ("g1", true)], Status::Pass),
        (&[("g1", true), ("g2", true), ("g1", false)], Status::Fail),
        (&[("g1", true), ("g2", false), ("g1", true)], Status::Fail),
    ] {
        assert_eq!(play(steps), Some(status), "{steps:?}");
    }
    let mut half = Session::new(catalog(gestures), 0);
    feed(&mut half, tape().wait(100).types("a"));
    half.close(None);
    let so_far = yebisu_check::result::items_so_far(half.catalog(), half.results());
    assert_eq!(
        so_far[0].status,
        Status::NotObserved,
        "the other half is still ahead"
    );
}

/// A cycle of two keys under two settings, with key reports of the host.
fn cycle() -> Value {
    json!([{"id": "g", "stage": "s", "title": "g", "steps": ["."], "seconds": 30,
        "cycle": {"host": "h1", "vary": [
                {"option": "key_reports", "values": [false, true]},
                {"option": "option_key", "values": ["native", "alt"]}],
            "before": [{"when": {"option_key": "alt"}, "acts": [{"do": "copy_text", "text": "clip"}]}],
            "keys": [
                {"press": "up", "gives": [
                    {"when": {"key_reports": true}, "input": "<up><up:up>"}, {"input": "<up>"}]},
                {"press": "alt-x", "in": {"key_reports": false}, "gives": [
                    {"when": {"option_key": "native"}, "input": "{one}"}, {"input": "<alt-x>"}]}]},
        "claims": [
            {"items": ["i/up"], "say": "x", "source": "hand", "checks": [{"check": "key_cycle", "press": "up"}]},
            {"items": ["i/x"], "say": "y", "source": "hand", "checks": [{"check": "key_cycle", "press": "alt-x"}]}]}])
}

/// The app: does what the cycle asks for, as the record would tell it.
fn arrange(session: &mut Session, acts: &[Act]) {
    let ms = session.ms() + 20;
    for act in acts {
        let event = match act {
            Act::Set { option, value } => Event::Screen {
                key: format!("mode.options.{option}"),
                value: value.clone(),
            },
            Act::ReportKeys { host, on } => Event::Host {
                host: host.clone(),
                did: if *on {
                    "report_keys"
                } else {
                    "report_keys off"
                }
                .to_owned(),
                spot: None,
            },
            Act::CopyText { .. } => continue,
            other => panic!("{other:?}"),
        };
        session.push(event, ms);
    }
}

/// Turns the cycle until it waits for the hand; the acts that it asked for.
fn turn(session: &mut Session) -> Vec<Act> {
    let mut all = Vec::new();
    for _ in 0..4 {
        let turned = session.turn_cycle(true, session.ms() + 10);
        arrange(session, &turned.acts);
        all.extend(turned.acts);
    }
    all
}

/// The hand presses what the card says `times` times, and the app is right.
fn press(session: &mut Session, times: usize) {
    let reports = session.saved().is_some_and(|saved| {
        let mut hosts = saved.record.iter().rev().filter_map(|e| match &e.event {
            Event::Host { did, .. } => Some(did.clone()),
            _ => None,
        });
        hosts.next().as_deref() == Some("report_keys")
    });
    let Some(asked) = session.asked_round() else {
        panic!("nothing is asked for")
    };
    for _ in 0..times {
        let tape = tape().wait(100);
        let tape = if asked.sign == "↑" {
            let tape = tape.down("up").got_key("up", KeyPhase::Down).up("up");
            if reports {
                tape.got_key("up", KeyPhase::Up)
            } else {
                tape
            }
        } else {
            let native = session.saved().is_some_and(|saved| {
                saved
                    .record
                    .iter()
                    .rev()
                    .find_map(|event| match &event.event {
                        Event::Screen { value, .. } => Some(value == "native"),
                        _ => None,
                    })
                    == Some(true)
            });
            let tape = tape.down("alt-x");
            if native {
                tape.commit("≈", false, true).got_text("≈")
            } else {
                tape.got_key("alt-x", KeyPhase::Down)
            }
            .up("alt-x")
        };
        feed(session, tape);
    }
}

#[test]
fn a_cycle_puts_the_next_setting_in_force_after_each_press() {
    let mut session = Session::new(catalog(cycle()), 0);
    assert_eq!(session.asked_round(), None, "nothing is arranged yet");
    let mut signs = Vec::new();
    let mut settings = Vec::new();
    for left in (1..=6).rev() {
        let acts = turn(&mut session);
        let Some(asked) = session.asked_round() else {
            panic!("nothing is asked with {left} left")
        };
        assert!(asked.ready);
        assert_eq!(asked.left, left);
        signs.push(asked.sign);
        settings.push(acts.len());
        press(&mut session, 1);
    }
    turn(&mut session);
    assert_eq!(signs, ["↑", "↑", "↑", "↑", "⌥X", "⌥X"]);
    // Only what is another setting than before is set; `before` comes with each.
    assert_eq!(settings, [2, 2, 2, 2, 2, 2]);
    assert_eq!(session.asked_round(), None, "it is through");
    assert_eq!(session.standing(), Standing::Settled);
    assert!(!session.tick(session.ms() + 900), "the hand may overshoot");
    assert!(session.tick(session.ms() + 1000));
}

/// A press too many or none at all: the rest goes on, and that round comes again.
#[test]
fn a_slip_of_the_hand_neither_spoils_the_rest_nor_passes() {
    let mut session = Session::new(catalog(cycle()), 0);
    let mut lefts = Vec::new();
    for times in [1, 2, 1, 1, 1, 1] {
        turn(&mut session);
        lefts.extend(session.asked_round().map(|asked| asked.left));
        press(&mut session, times);
    }
    turn(&mut session);
    assert_eq!(
        lefts,
        [6, 5, 5, 4, 3, 2],
        "the second round counts for nothing"
    );
    assert_eq!(session.standing(), Standing::Open);
    let verdicts: Vec<Verdict> = session
        .progress()
        .into_iter()
        .map(|one| one.verdict)
        .collect();
    assert_eq!(verdicts, [Verdict::Pending, Verdict::Pass]);
    let asked = session.asked_round().map(|asked| (asked.sign, asked.left));
    assert_eq!(
        asked,
        Some(("↑".to_owned(), 1)),
        "it comes again at the end"
    );
    press(&mut session, 1);
    assert_eq!(session.standing(), Standing::Settled);
}

/// A press that gives the wrong thing stays wrong: the cycle goes on with the rest.
#[test]
fn a_fault_is_not_asked_away() {
    let mut session = Session::new(catalog(cycle()), 0);
    turn(&mut session);
    feed(
        &mut session,
        tape()
            .wait(100)
            .down("up")
            .got_key("down", KeyPhase::Down)
            .up("up"),
    );
    turn(&mut session);
    assert_eq!(session.standing(), Standing::Failed);
    assert_eq!(session.asked_round().map(|asked| asked.left), Some(5));
    for _ in 0..5 {
        press(&mut session, 1);
        turn(&mut session);
    }
    assert_eq!(session.asked_round(), None);
    let verdicts: Vec<Verdict> = session
        .progress()
        .into_iter()
        .map(|one| one.verdict)
        .collect();
    assert!(matches!(verdicts[0], Verdict::Fail { .. }), "{verdicts:?}");
    assert_eq!(verdicts[1], Verdict::Pass);
}

/// Nobody presses before the setting shows in the record, and a setting that never
/// shows does not stop the cycle.
#[test]
fn the_card_asks_once_the_setting_is_in_force() {
    let mut session = Session::new(catalog(cycle()), 0);
    let turned = session.turn_cycle(true, 10);
    assert_eq!(turned.acts.len(), 2, "{turned:?}");
    for ms in [20, 200, 900] {
        let turned = session.turn_cycle(true, ms);
        assert!(
            turned.events.is_empty() && turned.acts.is_empty(),
            "{turned:?}"
        );
        assert_eq!(session.asked_round().map(|asked| asked.ready), Some(false));
    }
    let turned = session.turn_cycle(false, 1500);
    assert!(turned.events.is_empty(), "an act is still under way");
    let turned = session.turn_cycle(true, 1510);
    assert_eq!(turned.events.len(), 1);
    // The press came under no setting that the round is about, so it says nothing.
    feed(
        &mut session,
        tape()
            .wait(50)
            .down("up")
            .got_key("up", KeyPhase::Down)
            .up("up"),
    );
    assert_eq!(verdict(&session), Verdict::Pending);
    assert_eq!(session.asked_round().map(|asked| asked.left), Some(6));
}

/// A cycle may begin in the middle of its gesture, and goes on after a relaunch.
#[test]
fn a_cycle_begins_at_its_moment_and_outlives_the_process() {
    let mut gestures = cycle();
    gestures[0]["cycle"]["when"] = json!({"is": "link", "state": "connected"});
    let mut session = Session::new(catalog(gestures), 0);
    assert!(turn(&mut session).is_empty());
    assert_eq!(session.asked_round(), None);
    feed(&mut session, tape().link(LinkState::Connected, 2));
    turn(&mut session);
    press(&mut session, 1);
    turn(&mut session);
    assert_eq!(session.asked_round().map(|asked| asked.left), Some(5));
    let mut session = reopened(session);
    assert_eq!(session.asked_round().map(|asked| asked.left), Some(5));
    for _ in 0..5 {
        press(&mut session, 1);
        turn(&mut session);
    }
    assert_eq!(session.standing(), Standing::Settled);
}

#[test]
fn a_cycle_that_says_too_little_is_refused() {
    type Change<'a> = (&'a str, &'a dyn Fn(&mut Value));
    let refused: [Change<'_>; 8] = [
        ("nobody says what alt-x gives", &|g| {
            g["cycle"]["keys"][1]["gives"] =
                json!([{"when": {"option_key": "alt"}, "input": "<alt-x>"}]);
        }),
        ("no claim is about alt-x", &|g| {
            g["claims"][1]["checks"][0]["press"] = json!("up");
        }),
        ("is about no round", &|g| {
            g["claims"][1]["checks"] = json!([{"check": "key_cycle", "press": "alt-x"},
                {"check": "key_cycle", "press": "alt-x", "in": {"key_reports": true}}]);
        }),
        ("without a cycle", &|g| {
            g["cycle"] = json!(null);
        }),
        ("one of the three", &|g| {
            g["cycle"]["keys"] = json!([]);
        }),
        ("varies options or lists its states", &|g| {
            g["cycle"]["states"] = json!([{"key_reports": false, "option_key": "alt"}]);
        }),
        ("comes twice in the cycle", &|g| {
            g["cycle"]["keys"][1]["press"] = json!("up");
        }),
        ("no claim is about the text a", &|g| {
            g["cycle"]["keys"] = json!([]);
            g["cycle"]["targets"] = json!([{"name": "a", "by": "finger", "block": "abc",
                "from": {"column": 0}, "to": {"column": 2}, "ends": {"is": "copied"}}]);
            g["claims"] = json!([{"items": ["i/1"], "say": "x", "source": "hand", "checks": [receives("a")]}]);
        }),
    ];
    for (why, change) in refused {
        let mut gestures = cycle();
        change(&mut gestures[0]);
        match parse(gestures) {
            Ok(_) => panic!("{why}: accepted"),
            Err(error) => assert!(error.contains(why), "{why}: {error}"),
        }
    }
}

#[test]
fn a_chord_has_the_signs_of_the_setup_pages() {
    for (chord, shown) in [
        ("left", "←"),
        ("ctrl-g", "⌃G"),
        ("cmd-shift-v", "⇧⌘V"),
        ("ctrl-alt-shift-cmd-enter", "⌃⌥⇧⌘Return"),
        ("escape", "Esc"),
        ("x", "X"),
    ] {
        assert_eq!(signs(chord), shown);
    }
}

/// The control does not answer: the owner says so, and it is yebisu's fault. Before the
/// hand did anything it is nobody's.
#[test]
fn a_word_of_a_cycle_that_gives_nothing_has_failed() {
    let gestures = json!([{"id": "g", "stage": "s", "title": "g", "steps": ["."], "seconds": 30,
        "cycle": {"host": "h1", "asks": [
            {"name": "compact", "say": "Compact", "hand": {"is": "touched", "phase": "ended"},
                "done": {"is": "screen", "key": "chosen", "value": "compact"}},
            {"name": "home", "say": "ホーム", "hand": {"is": "lifecycle", "phase": "background"},
                "done": {"is": "lifecycle", "phase": "active"}}]},
        "claims": [{"items": ["i/1"], "say": "x", "source": "hand", "checks": [
            {"check": "in_round", "round": "compact", "checks": [
                {"check": "seen", "what": {"is": "screen", "key": "chosen"}, "times": {"exactly": 1}}]}]}]}]);
    let mut session = Session::new(catalog(gestures.clone()), 0);
    turn(&mut session);
    assert_eq!(
        session.asked_round().map(|asked| asked.sign).as_deref(),
        Some("Compact")
    );
    session.nothing_happened(session.ms() + 10);
    assert_eq!(verdict(&session), Verdict::Pending, "nobody touched it");
    feed(&mut session, tape().tap());
    session.nothing_happened(session.ms() + 10);
    assert!(
        matches!(verdict(&session), Verdict::Fail { .. }),
        "{:?}",
        verdict(&session)
    );
    // A right app, and the last word is no control.
    let mut session = Session::new(catalog(gestures), 0);
    turn(&mut session);
    feed(
        &mut session,
        tape().tap().screen("chosen", json!("compact")),
    );
    drop(session.due(session.ms() + 300));
    turn(&mut session);
    assert_eq!(
        session.asked_round().map(|asked| asked.sign).as_deref(),
        Some("ホーム")
    );
    assert_eq!(session.standing(), Standing::Settled);
}

#[test]
fn a_hint_stands_only_while_it_is_needed() {
    let gestures = json!([{"id": "g", "stage": "s", "title": "g", "steps": ["."], "seconds": 5,
        "hints": [
            {"say": "Paste を選びます。", "when": {"is": "lifecycle", "phase": "active"},
                "until": {"is": "menu", "name": "edit", "picked": "paste"}},
            {"at": "link_card.open"}],
        "claims": [{"items": ["i/1"], "say": "x", "source": "hand", "checks": [receives("a")]}]}]);
    let mut session = Session::new(catalog(gestures), 0);
    let count = |session: &Session| session.hints().len();
    assert_eq!(count(&session), 1, "the ring stands all the time");
    feed(
        &mut session,
        tape().lifecycle(yebisu_check::event::Phase::Active),
    );
    assert_eq!(count(&session), 2);
    feed(
        &mut session,
        tape().add(Event::Menu {
            name: "edit".into(),
            items: Vec::new(),
            id: None,
            picked: Some("paste".into()),
            ended: None,
        }),
    );
    assert_eq!(count(&session), 1);
}

/// Each attempt has a word of its own, in what the card says, what the app does and what
/// the claims ask for.
#[test]
fn a_word_changes_with_the_attempt() {
    let gesture = |words: Value| {
        json!([{"id": "g", "stage": "s", "title": "g", "steps": ["{word} と打つ"], "text": "{word}",
            "seconds": 5, "words": words, "prepare": [{"do": "copy_text", "text": "{word}"}],
            "claims": [{"items": ["i/1"], "say": "x", "source": "hand", "checks": [receives("{word}")]}]}])
    };
    let mut session = Session::new(catalog(gesture(json!(["ka", "ki"]))), 0);
    let text = |session: &Session| session.gesture().and_then(|one| one.text.clone());
    assert_eq!(text(&session).as_deref(), Some("ka"));
    feed(&mut session, tape().wait(100).types("ki"));
    assert!(matches!(verdict(&session), Verdict::Fail { .. }));
    session.again();
    assert_eq!(text(&session).as_deref(), Some("ki"));
    let mut session = reopened(session);
    assert_eq!(text(&session).as_deref(), Some("ki"));
    feed(&mut session, tape().wait(100).types("ki"));
    assert_eq!(verdict(&session), Verdict::Pass);
    session.again();
    assert_eq!(text(&session).as_deref(), Some("ka"), "it begins anew");
    assert!(
        parse(gesture(json!([]))).is_err(),
        "a word that is not there"
    );
    assert!(parse(gesture(json!(["a\"b"]))).is_err());
}

/// The second gesture counts only where the first could not decide.
#[test]
fn a_gesture_can_stand_for_another() {
    let gesture = |id: &str, instead: Value| {
        json!({"id": id, "stage": "s", "title": "g", "steps": ["."], "seconds": 5, "claims": [
            {"items": ["i/1"], "say": "x", "source": "hand", "instead_of": instead, "checks": [receives("a")]}]})
    };
    // The one that stands in may come first.
    let gestures = json!([
        gesture("second", json!("first")),
        gesture("first", json!(null))
    ]);
    let play = |second: &str, first: &str| {
        let mut session = Session::new(catalog(gestures.clone()), 0);
        for typed in [second, first] {
            if !typed.is_empty() {
                feed(&mut session, tape().wait(100).types(typed));
            }
            session.close(None);
        }
        items(session.results())[0].status
    };
    for (second, first, status) in [
        ("a", "", Status::Pass),
        ("b", "", Status::Fail),
        ("", "a", Status::Pass),
        ("b", "a", Status::Pass),
        ("a", "b", Status::Fail),
        ("", "", Status::NotObserved),
    ] {
        assert_eq!(play(second, first), status, "{second:?} {first:?}");
    }
    // What the page of the session offers to do again.
    let open = |second: &str, first: &str| {
        let mut session = Session::new(catalog(gestures.clone()), 0);
        for typed in [second, first] {
            if !typed.is_empty() {
                feed(&mut session, tape().wait(100).types(typed));
            }
            session.close(None);
        }
        let open = |id: &str| !left_open(id, session.results()).is_empty();
        (open("second"), open("first"))
    };
    for (second, first, left) in [
        ("a", "", (false, false)),
        ("", "a", (false, false)),
        ("", "", (false, true)),
    ] {
        assert_eq!(open(second, first), left, "{second:?} {first:?}");
    }
    // The one that stands in is over, and the session stopped before the other.
    let mut half = Session::new(catalog(gestures.clone()), 0);
    half.close(None);
    assert_eq!(items(half.results())[0].status, Status::NotObserved);
    assert!(left_open("second", half.results()).is_empty());
    let strange = json!([gesture("second", json!("other"))]);
    assert!(parse(strange).is_err());
}

/// A host that keeps its dial waiting until the hand did something: silence is not
/// yebisu's until then, and is after it.
#[test]
fn yebisu_owes_nothing_while_a_host_holds_its_dial_back() {
    let gestures = |lets_go: bool| {
        let cues = json!([{"when": {"is": "key", "chord": "c", "phase": "up"},
            "act": {"do": "let_go", "host": "h1"}}]);
        json!([{"id": "g", "stage": "s", "title": "g", "steps": ["."], "seconds": 5,
            "prepare": [{"do": "fault", "host": "h1", "kind": {"slow_dial": 60000}}],
            "cues": if lets_go { cues } else { json!([]) },
            "claims": [{"items": ["i/1"], "say": "x", "source": "hand",
                "only_if": [{"check": "seen", "what": {"is": "touched"}, "times": {"at_least": 1}}],
                "checks": [{"check": "seen", "what": {"is": "link", "state": "connected"},
                    "times": {"at_least": 1}}]}]}])
    };
    assert!(
        parse(gestures(false)).is_err(),
        "a right app would look dead"
    );
    let mut session = Session::new(catalog(gestures(true)), 0);
    feed(&mut session, tape().tap().host("fault slow_dial"));
    drop(session.due(session.ms() + 30_000));
    assert_eq!(verdict(&session), Verdict::Pending);
    feed(&mut session, tape().up("c").host("let_go"));
    drop(session.due(session.ms() + 5_000));
    assert!(
        matches!(verdict(&session), Verdict::Fail { .. }),
        "{:?}",
        verdict(&session)
    );
}

/// Nobody does a gesture that an earlier one left nothing for. Once that one is done the
/// other can be done as well.
#[test]
fn a_gesture_that_can_settle_nothing_is_passed_over() {
    let mut gestures = halves();
    let mut third = gestures[1].clone();
    third["id"] = json!("other");
    third["claims"][0]["items"] = json!(["i/4"]);
    third["claims"][0]["only_if"] = json!([]);
    gestures
        .as_array_mut()
        .into_iter()
        .for_each(|all| all.push(third.clone()));
    let id = |session: &Session| session.gesture().map(|gesture| gesture.id.clone());
    let waits = |session: &Session| {
        let gesture = session.catalog().gestures.get(1);
        let first = gesture.and_then(|gesture| session.waits_for(gesture));
        first.map(|first| first.id.clone())
    };
    let status = |session: &Session, item: &str| {
        let items = items(session.results());
        items
            .iter()
            .find(|one| one.item == item)
            .map(|one| one.status)
    };
    let mut session = Session::new(catalog(gestures.clone()), 0);
    assert_eq!(waits(&session).as_deref(), Some("look"));
    session.close(Some("今日は時間がない"));
    assert_eq!(id(&session).as_deref(), Some("other"));
    assert_eq!(status(&session, "i/3"), Some(Status::NotObserved));
    let why = &session
        .results()
        .iter()
        .find(|claim| claim.gesture == "use")
        .map(|one| one.why.clone());
    assert!(
        why.as_ref().is_some_and(|why| why.contains("look/shape")),
        "{why:?}"
    );
    // The record has no gap for it.
    let began = session.began().map(|event| event.seq);
    assert_eq!(began, Some(2));
    session.close(None);
    // What the owner saw was another thing: done again that changes nothing.
    let back = |session: &mut Session, id: &str| {
        let went_back = session.go_back(id);
        assert!(went_back.is_ok(), "{went_back:?}");
    };
    back(&mut session, "look");
    feed(&mut session, tape().keyboard(Placement::Split).types("a"));
    answer(&mut session, "one");
    session.close(None);
    assert_eq!(waits(&session).as_deref(), Some("look"));
    back(&mut session, "look");
    let split = tape().window(744.0, 1133.0, 40).keyboard(Placement::Split);
    feed(&mut session, split.types("a"));
    answer(&mut session, "two");
    session.close(None);
    assert_eq!(waits(&session), None);
    back(&mut session, "use");
    feed(&mut session, tape().types("b"));
    session.close(None);
    assert_eq!(status(&session, "i/3"), Some(Status::Pass));
    assert_eq!(session.standing(), Standing::Finished);
}
