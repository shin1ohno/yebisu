//! A claim as a whole: its conditions, silence after the hand did its part, and
//! what it writes into the result.
mod support;

use serde_json::{Value, json};
use support::{Tape, tape};
use yebisu_check::{
    catalog::Claim,
    checks::{Seen, Verdict},
    event::{Event, KeyPhase, LinkState, Origin, Outcome, Phase},
};

/// How long yebisu has in these tests.
const SETTLE: u64 = 3000;

fn claim(only_if: Value, checks: Value) -> Claim {
    let text = json!({"items": ["i/1"], "say": "x", "source": "hand",
        "only_if": only_if, "checks": checks});
    match serde_json::from_value(text.clone()) {
        Ok(claim) => claim,
        Err(error) => panic!("{text}: {error}"),
    }
}

fn judge(claim: &Claim, tape: &Tape) -> Verdict {
    claim.judge(&Seen::new(&tape.events, tape.start).at(tape.ms()), SETTLE)
}

fn why(verdict: &Verdict) -> &str {
    match verdict {
        Verdict::Fail { why, .. } | Verdict::Undecided { why, .. } => why,
        _ => "",
    }
}

#[track_caller]
fn fails(claim: &Claim, tape: &Tape, says: &str) {
    let verdict = judge(claim, tape);
    assert!(
        matches!(verdict, Verdict::Fail { .. }) && why(&verdict).contains(says),
        "wanted a failure about {says:?}, got {verdict:?}"
    );
}

#[track_caller]
fn stays_open(claim: &Claim, tape: &Tape) {
    let verdict = judge(claim, tape);
    assert!(
        matches!(verdict, Verdict::Pending | Verdict::Undecided { .. }),
        "wanted no answer, got {verdict:?}"
    );
}

#[track_caller]
fn passes(claim: &Claim, tape: &Tape) {
    assert_eq!(judge(claim, tape), Verdict::Pass);
}

fn start() -> Tape {
    tape().wait(300)
}

fn key(chord: &str, phase: &str) -> Value {
    json!({"is":"key","chord":chord,"phase":phase,"origin":"hardware"})
}

fn seen(what: &Value) -> Value {
    json!({"check":"seen","what":what,"times":{"at_least":1}})
}

/// The hand presses Command-T; `Command` says what yebisu made of it.
fn chord(tape: Tape) -> Tape {
    tape.key_event("cmd-t", KeyPhase::Down, Outcome::Command("new_tab".into()))
        .up("cmd-t")
}

fn tab() -> Value {
    json!({"is":"request","method":"tab.create"})
}

fn asks_for_a_tab(tape: Tape) -> Tape {
    tape.request("tab.create", json!({}))
}

/// Every check that used to wait for good when the effect never came.
#[test]
fn nothing_at_all_after_the_stimulus_is_a_failure() {
    let pressed = json!([seen(&key("cmd-t", "up"))]);
    let open = json!({"screen":"palette.open"});
    let given = key("cmd-t", "up");
    let quiet = || chord(start().screen("palette.open", json!(false)));
    // The check, what the failure says, and what settles it instead.
    type Row = (Value, Value, &'static str, fn(Tape) -> Tape);
    let rows: Vec<Row> = vec![
        (
            pressed.clone(),
            json!({"check":"seen","what":tab(),"times":{"exactly":1}}),
            "tab.create",
            asks_for_a_tab,
        ),
        (
            pressed.clone(),
            json!({"check":"receives","stream":"x"}),
            "wanted \"x\"",
            |tape| tape.got_text("x"),
        ),
        (
            json!([]),
            json!({"check":"is","fact":open,"value":true,"given":given}),
            "palette.open",
            |tape| tape.screen("palette.open", json!(true)),
        ),
        (
            json!([]),
            json!({"check":"changed","fact":open,"across":given}),
            "stayed false",
            |tape| tape.screen("palette.open", json!(true)),
        ),
        (
            json!([]),
            json!({"check":"moved","fact":"rows","fewer":true,"across":given}),
            "stayed 60",
            |tape| tape.window(1032.0, 1376.0, 40),
        ),
        (
            json!([]),
            json!({"check":"follows","first":given,"then":tab()}),
            "tab.create",
            asks_for_a_tab,
        ),
        (
            pressed.clone(),
            json!({"check":"lands_in","at":"h1/p1"}),
            "h1/p1 received nothing",
            |tape| tape.got_text("x"),
        ),
        (
            json!([]),
            json!({"check":"placed","part":"palette","inside":"window","given":given}),
            "palette was never painted",
            |tape| tape.part("palette", "", support::rect(10.0, 10.0, 90.0, 90.0)),
        ),
        (
            json!([]),
            json!({"check":"during","from":given,"checks":[seen(&tab())]}),
            "tab.create",
            asks_for_a_tab,
        ),
    ];
    for (only_if, check, says, settles) in rows {
        let claim = claim(only_if, json!([check]));
        let window = |tape: Tape| {
            let mut tape = tape;
            tape.events.insert(0, {
                let mut first = tape.events[0].clone();
                first.event = Event::Geometry {
                    width: 1032.0,
                    height: 1376.0,
                    columns: 100,
                    rows: 60,
                    terminal: support::AREA,
                    screen: None,
                    cell: None,
                };
                first
            });
            tape.start += 1;
            tape
        };
        let early = window(quiet().wait(SETTLE - 100));
        stays_open(&claim, &early);
        let late = window(quiet().wait(SETTLE + 100));
        fails(&claim, &late, says);
        let verdict = judge(&claim, &late);
        let Verdict::Fail { at, .. } = verdict else {
            panic!("{check}")
        };
        // It points at the last thing that the hand did.
        let released = late.events.iter().rev();
        let released = released.map(|event| (event.seq, &event.event));
        let released = released
            .filter(|(_, event)| matches!(event, Event::Key { .. }))
            .map(|(seq, _)| seq);
        assert_eq!(at, released.take(1).collect::<Vec<_>>(), "{check}");
        passes(&claim, &window(settles(quiet()).wait(SETTLE + 100)));
        // Nobody pressed anything: nothing is missing.
        let idle = start().screen("palette.open", json!(false));
        stays_open(&claim, &window(idle.wait(60_000)));
    }
}

/// An app that wakes up with the next press has not done what the first one
/// asked for, also when the record looks right in the end.
#[test]
fn an_effect_after_the_silence_does_not_take_the_failure_back() {
    let claim = claim(
        json!([seen(&key("cmd-t", "up"))]),
        json!([{"check":"seen","what":tab(),"times":{"exactly":1}}]),
    );
    let late = asks_for_a_tab(chord(chord(start()).wait(SETTLE + 500)));
    fails(&claim, &late, "tab.create");
    let soon = asks_for_a_tab(chord(start()).wait(SETTLE - 500)).wait(SETTLE + 500);
    passes(&claim, &soon);
}

/// What is painted does not end the silence of the hand, and may be late too.
#[test]
fn a_picture_that_comes_too_late_is_late() {
    let painted = json!({"is":"drawn","part":"palette"});
    let claim = claim(json!([seen(&key("cmd-t", "up"))]), json!([seen(&painted)]));
    let after = |ms: u64| {
        chord(start())
            .wait(ms)
            .part("palette", "", support::rect(1.0, 1.0, 9.0, 9.0))
    };
    passes(&claim, &after(SETTLE - 500).wait(SETTLE));
    fails(&claim, &after(SETTLE + 500), "palette");
    fails(&claim, &after(SETTLE + 500).types("a"), "palette");
}

#[test]
fn the_owner_can_say_that_nothing_happened() {
    let claim = claim(json!([seen(&key("cmd-t", "up"))]), json!([seen(&tab())]));
    let told = |tape: Tape| tape.wait(100).add(Event::NothingHappened);
    stays_open(&claim, &chord(start()).wait(100));
    fails(&claim, &told(chord(start())), "tab.create");
    // The record knows of no press: UIKit may have kept it to itself.
    stays_open(&claim, &told(start()));
    passes(&claim, &told(asks_for_a_tab(chord(start()))));
}

/// While yebisu is not on the screen it owes nothing.
#[test]
fn time_away_is_no_silence() {
    let away = json!({"is":"lifecycle","phase":"background"});
    let claim = claim(
        json!([seen(&away)]),
        json!([seen(&json!({"is":"link","state":"connected"}))]),
    );
    let trip = || {
        start()
            .lifecycle(Phase::Inactive)
            .lifecycle(Phase::Background)
            .wait(30_000)
    };
    stays_open(&claim, &trip());
    passes(
        &claim,
        &trip()
            .lifecycle(Phase::Active)
            .link(LinkState::Connected, 2),
    );
    fails(
        &claim,
        &trip().lifecycle(Phase::Active).wait(SETTLE + 1),
        "connected",
    );
}

/// The hand pauses before its last act, or has not begun: that is not silence.
#[test]
fn a_hand_that_is_not_through_fails_nothing() {
    let marked = json!({"is":"marked","field":"terminal","refused_too":true});
    let confirmed = json!({"is":"after","first":marked,"then":key("enter","up")});
    let claim = claim(
        json!([seen(&marked)]),
        json!([
            {"check":"stays_marked","field":"terminal"},
            {"check":"receives","stream":"{commits}"},
            seen(&confirmed)
        ]),
    );
    let looking = || start().reading("きょう").wait(20_000);
    stays_open(&claim, &looking());
    passes(&claim, &looking().confirm("今日"));
    // The Return is swallowed: nothing was confirmed.
    fails(
        &claim,
        &looking().up("enter").wait(SETTLE + 1),
        "no marked text was confirmed",
    );
    // What is wrong shows at once, and the hand need not go on.
    fails(&claim, &looking().discard(), "dropped");
}

/// While any check still waits for the hand, nothing that is missing counts;
/// once the hand is through it does.
#[test]
fn every_check_that_waits_for_the_hand_holds_silence_back() {
    use support::{drawn, rect};
    use yebisu_check::event::{Pointer, TouchPhase::Began};
    let popup = json!({"is":"host","did":"popup"});
    let field = "terminal";
    // The check, the hand in the middle of it, and the same hand when it is done.
    type Row = (Value, fn(Tape) -> Tape, Option<fn(Tape) -> Tape>);
    let rows: Vec<Row> = vec![
        (
            json!({"check":"composition_survives","field":field,"across":{"is":"rotated"},"times":2}),
            |tape| tape.reading("あ").landscape(),
            Some(|tape| tape.portrait()),
        ),
        (
            json!({"check":"clause_edited","field":field,"then_edited":true}),
            |tape| {
                let tape = tape.clause("今日は日本語を", (3, 6));
                tape.mark("今日はを", (3, 3)).up("backspace")
            },
            None,
        ),
        (
            json!({"check":"scrolls","how":"follows"}),
            |tape| tape.touch(Pointer::Finger, Began, 300.0, 300.0),
            None,
        ),
        (json!({"check":"scrolls","how":"caught"}), Tape::tap, None),
        (
            json!({"check":"composition_discarded","field":field,"same_again":true}),
            |tape| tape.reading("あい").discard(),
            Some(|tape| tape.reading("あい").commit("あい", true, true).up("enter")),
        ),
        (
            json!({"check":"painted_as_marked","field":field}),
            |tape| {
                tape.mark("あ", (1, 1))
                    .part("composition", "あ", drawn(0, 1))
            },
            None,
        ),
        (
            json!({"check":"cancelled_by","field":field,"chord":"escape"}),
            |tape| tape.reading("あ"),
            Some(|tape| tape.up("escape")),
        ),
        (
            json!({"check":"receives_nothing","given":popup,"until":{"is":"host","did":"popup off"}}),
            |tape| tape.host("popup"),
            Some(|tape| tape.host("popup off")),
        ),
        (
            json!({"check":"during","from":popup,"each":true,"times":{"exactly":2},
                "checks":[{"check":"never","what":{"is":"any_input"},"given":popup}]}),
            |tape| tape.host("popup"),
            Some(|tape| tape.wait(500).host("popup")),
        ),
        (
            json!({"check":"during","from":popup,"until":{"is":"host","did":"popup off"},
                "checks":[{"check":"never","what":{"is":"any_input"},"given":popup}]}),
            |tape| tape.host("popup"),
            Some(|tape| tape.host("popup off")),
        ),
        (
            json!({"check":"kept","fact":{"screen":"palette.open"},"across":popup,
                "until":{"is":"host","did":"popup off"}}),
            |tape| tape.host("popup"),
            Some(|tape| tape.host("popup off")),
        ),
        (
            json!({"check":"selects","pointer":"finger","block":"abc"}),
            Tape::tap,
            None,
        ),
        (
            json!({"check":"placed","part":"palette","inside":"window","given":popup}),
            |tape| tape.part("palette", "", rect(1.0, 1.0, 9.0, 9.0)),
            Some(|tape| tape.host("popup")),
        ),
        (
            json!({"check":"each_press_once","min":9}),
            |tape| tape.types("a"),
            None,
        ),
    ];
    for (check, middle, end) in rows {
        let claim = claim(
            json!([seen(&key("cmd-t", "up"))]),
            json!([seen(&tab()), check]),
        );
        let begun = || {
            let tape = start().portrait().screen("palette.open", json!(false));
            middle(chord(tape))
        };
        stays_open(&claim, &begun().wait(SETTLE + 2000));
        if let Some(end) = end {
            let done = end(begun().wait(SETTLE + 2000)).wait(SETTLE + 2000);
            let verdict = judge(&claim, &done);
            assert!(
                matches!(verdict, Verdict::Fail { .. }),
                "{check}: {verdict:?}"
            );
        }
    }
}

/// The hand stops at the chord that did nothing; it need not do the others.
#[test]
fn a_dead_chord_fails_before_the_others_are_done() {
    let claim = claim(
        json!([]),
        json!([{"check":"during","each":true,"times":{"exactly":9},
            "from":key("cmd-t","down"),
            "checks":[{"check":"seen","what":tab(),"times":{"exactly":1}}]}]),
    );
    let two = || {
        let one = asks_for_a_tab(chord(start())).wait(500);
        asks_for_a_tab(chord(one))
    };
    stays_open(&claim, &two().wait(60_000));
    fails(
        &claim,
        &chord(two().wait(500)).wait(SETTLE + 1),
        "tab.create",
    );
}

/// A sequence lacks only its next step, and that one is the host's or the
/// hand's.
#[test]
fn the_next_step_of_a_sequence_says_who_is_late() {
    let sequence = json!({"is":"after","first":{"is":"host","did":"focus_pane p2"},
        "then":{"is":"after","first":{"is":"touched","pointer":"finger","phase":"ended"},
            "then":{"is":"focus","field":"terminal"}}});
    let claim = claim(
        json!([seen(
            &json!({"is":"any_key","origin":"hardware","phase":"up"})
        )]),
        json!([seen(&sequence)]),
    );
    let typed = || start().types("a").wait(SETTLE + 1);
    stays_open(&claim, &typed());
    let switched = || typed().host("focus_pane p2").wait(SETTLE + 1);
    stays_open(&claim, &switched());
    fails(&claim, &switched().tap().wait(SETTLE + 1), "focus");
}

/// What iPadOS does by itself is nothing that yebisu owes.
#[test]
fn silence_of_ipados_fails_nothing() {
    let marked = json!({"is":"marked","field":"terminal","refused_too":true});
    let confirmed = json!({"is":"after","first":marked,"then":key("enter","up")});
    let claim = claim(
        json!([seen(&marked), seen(&confirmed)]),
        json!([{"check":"candidate_on_clause"}]),
    );
    let unasked = start()
        .reading("きょうは")
        .mark("今日は日本語を", (3, 6))
        .wait(900)
        .confirm("今日は日本語を")
        .wait(60_000);
    stays_open(&claim, &unasked);
}

#[test]
fn a_condition_that_was_not_given_ends_neither_way() {
    let inactive = json!({"is":"lifecycle","phase":"inactive"});
    let only_inactive = json!([
        seen(&inactive),
        {"check":"never","what":{"is":"lifecycle","phase":"background"},"given":inactive}
    ]);
    let claim = claim(
        only_inactive,
        json!([{"check":"never","what":{"is":"link","state":"disconnected"},"given":inactive}]),
    );
    let trip = |gone: bool, lost: bool| {
        let mut tape = start().lifecycle(Phase::Inactive);
        if gone {
            tape = tape.lifecycle(Phase::Background);
        }
        if lost {
            tape = tape.link(LinkState::Disconnected, 1);
        }
        tape.wait(6000).lifecycle(Phase::Active)
    };
    passes(&claim, &trip(false, false));
    fails(&claim, &trip(false, true), "happened 1 times");
    // It was in the background: right or wrong, it says nothing about this.
    for lost in [false, true] {
        let verdict = judge(&claim, &trip(true, lost));
        assert!(matches!(verdict, Verdict::Undecided { .. }), "{verdict:?}");
        let why = why(&verdict);
        assert!(
            why.contains("not given") && why.contains("background"),
            "{why}"
        );
    }
    let nobody = judge(&claim, &start().wait(60_000));
    assert!(why(&nobody).contains("inactive"), "{nobody:?}");
}

/// A condition that holds from the beginning is no act of the hand.
#[test]
fn a_state_as_a_condition_starts_no_clock() {
    let claim = claim(
        json!([{"check":"is","fact":"keyboard","value":"docked","given":{"is":"start"}}]),
        json!([seen(&tab())]),
    );
    let reading = tape()
        .keyboard(yebisu_check::event::Placement::Docked)
        .begin()
        .wait(60_000);
    stays_open(&claim, &reading);
    passes(&claim, &asks_for_a_tab(reading));
}

/// What yebisu painted is a condition, but no act of the hand either.
#[test]
fn a_picture_as_a_condition_starts_no_clock() {
    let card = json!({"is":"drawn","part":"link_card"});
    let claim = claim(json!([seen(&card)]), json!([seen(&tab())]));
    let shown = start().part("link_card", "", support::rect(1.0, 1.0, 9.0, 9.0));
    stays_open(&claim, &shown.clone().wait(SETTLE + 1));
    passes(&claim, &asks_for_a_tab(shown));
}

/// Nothing is decided over a hole, also not by silence.
#[test]
fn silence_over_a_hole_says_nothing() {
    let claim = claim(json!([seen(&key("cmd-t", "up"))]), json!([seen(&tab())]));
    let holed = chord(start()).add(Event::Lost { count: 1 }).wait(60_000);
    assert_eq!(judge(&claim, &holed), Verdict::Pending);
}

#[test]
fn a_note_holds_the_value_and_none_is_one() {
    let given = key("d", "down");
    let note = |what: Value, tape: &Tape| {
        let claim = claim(
            json!([]),
            json!([{"check":"noted","name":"n","what":what,"given":given}]),
        );
        let seen = Seen::new(&tape.events, tape.start).at(tape.ms());
        let notes = claim.notes(&seen);
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].name, "n");
        notes[0].value.clone()
    };
    let lost = start().letter_down('d').up("d").wait(1000);
    let came = start().types("d").wait(1000);
    assert_eq!(note(json!("received"), &lost), json!("none"));
    assert_eq!(note(json!("received"), &came), json!("d"));
    assert_eq!(note(json!({"fact":"language"}), &came), json!("none"));
    assert_eq!(note(json!({"fact":"rows"}), &came), json!("none"));
    let question = json!({"question":"model"});
    assert_eq!(note(question.clone(), &came), json!("none"));
    let told = came.clone().answer("model", "folio");
    assert_eq!(note(question, &told), json!("folio"));
    let status = json!({"pattern":{"is":"drawn","part":"status_line"}});
    assert_eq!(note(status.clone(), &came), json!("none"));
    let shown = came.part("status_line", "paused", support::rect(0.0, 0.0, 9.0, 9.0));
    let value = note(status, &shown);
    assert_eq!(value["times"], json!(1));
    assert_eq!(value["last"]["text"], json!("paused"));
}

/// What a part writes down is what happened in it, and each part writes its own.
#[test]
fn a_note_inside_a_part_is_about_that_part() {
    let round = |each: bool| {
        claim(
            json!([]),
            json!([{"check":"during","from":{"is":"host","did":"popup"},
                "until":{"is":"host","did":"popup off"},"each":each,"times":{"at_least":1},
                "checks":[{"check":"noted","name":"n","what":"received","given":{"is":"start"}}]}]),
        )
    };
    let part = |tape: Tape, text: &str| tape.host("popup").types(text).host("popup off");
    let tape = part(part(start().types("x"), "a").types("y"), "b").types("z");
    let notes = |claim: &Claim| {
        let seen = Seen::new(&tape.events, tape.start).at(tape.ms());
        let notes = claim.notes(&seen).into_iter();
        notes
            .map(|note| (note.name, note.value))
            .collect::<Vec<_>>()
    };
    assert_eq!(notes(&round(false)), [("n".to_owned(), json!("a"))]);
    assert_eq!(
        notes(&round(true)),
        [
            ("n, part 1".to_owned(), json!("a")),
            ("n, part 2".to_owned(), json!("b"))
        ]
    );
}

/// yebisu refuses what the hand marks: nothing can be painted then, and that is
/// no hand that is late.
#[test]
fn refused_marks_are_not_waited_for() {
    let marked = json!({"is":"marked","field":"terminal","refused_too":true});
    let confirmed = json!({"is":"after","first":marked,"then":key("enter","up")});
    let claim = claim(
        json!([seen(&marked)]),
        json!([{"check":"painted_as_marked","field":"terminal"}, seen(&confirmed)]),
    );
    let refused = |text: &str| Event::Mark {
        field: yebisu_check::event::Field::Terminal,
        text: text.into(),
        selected: None,
        accepted: false,
        at: None,
        client: None,
        retired: false,
    };
    let typed = || start().add(refused("き")).up("k").wait(300);
    stays_open(&claim, &typed().wait(SETTLE + 1));
    fails(
        &claim,
        &typed().up("enter").wait(SETTLE + 1),
        "refused the marked text",
    );
}

/// Shift with 9 types `(` on a US keyboard and `)` on a Japanese one. A record without the
/// places of the keys tells no layout, and must not pass as if it did.
#[test]
fn the_layout_is_told_by_two_keys() {
    let noted = claim(
        json!([]),
        json!([{"check":"noted","name":"n","what":"layout","given":{"is":"any_key","origin":"hardware"}}]),
    );
    let press = |tape: Tape, sign: &str, place: Option<u16>| {
        tape.add(Event::Key {
            phase: KeyPhase::Down,
            chord: sign.into(),
            origin: Origin::Hardware,
            outcome: Outcome::InputMethod,
            usage: place,
            characters: place.map(|_| sign.to_owned()),
        })
        .up(sign)
    };
    for (open, close, kind) in [
        (0x26, 0x27, "US"),
        (0x25, 0x26, "Japanese"),
        (0x26, 0x2d, "another"),
    ] {
        let tape = press(press(start(), "(", Some(open)), ")", Some(close)).wait(2000);
        passes(&noted, &tape);
        let seen = Seen::new(&tape.events, tape.start).at(tape.ms());
        let value = json!({"(": open, ")": close, "layout": kind});
        assert_eq!(noted.notes(&seen)[0].value, value);
    }
    let unknown = press(press(start(), "(", None), ")", None).wait(2000);
    stays_open(&noted, &unknown);
}

#[test]
fn the_first_lost_press_is_named() {
    let claim = claim(
        json!([]),
        json!([{"check":"noted","name":"n","what":"lost_press","given":{"is":"discarded"}}]),
    );
    let note = |tape: Tape| {
        let seen = Seen::new(&tape.events, tape.start).at(tape.ms());
        claim.notes(&seen)[0].value.clone()
    };
    let dropped = || start().reading("へん").discard().wait(500);
    let press = |tape: Tape, key: &str, text: &str| {
        let end = text.encode_utf16().count();
        tape.wait(150).mark(text, (end, end)).up(key)
    };
    assert_eq!(
        note(press(press(dropped(), "h", "h"), "e", "へ")),
        json!("none")
    );
    // The first press after the discard never became a mark.
    let first = press(dropped().wait(150).up("h"), "e", "え");
    assert_eq!(note(first), json!("h"));
}
