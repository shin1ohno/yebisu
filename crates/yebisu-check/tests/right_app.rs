//! What a right app and an ordinary hand leave behind must not look like a
//! fault: a hand that rolls from key to key, throws the text, rests before it
//! drags, or picks another word than before.
mod support;

use serde_json::{Value, json};
use support::{Table, Tape, Want::*, drawn, rect, table, tape};
use yebisu_check::{
    catalog::Claim,
    checks::{Seen, Verdict},
    event::{
        At, By, Event, Field, KeyPhase, Opening, Outcome, Phase, Pointer, Received,
        TouchPhase::{Began, Ended, Moved},
    },
};

const SETTLE: u64 = 3000;

fn start() -> Tape {
    tape().wait(300)
}

#[track_caller]
fn run(tables: &[Table]) {
    let wrong: Vec<String> = tables.iter().flat_map(Table::run).collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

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

fn is_open(verdict: &Verdict) -> bool {
    matches!(verdict, Verdict::Pending | Verdict::Undecided { .. })
}

#[track_caller]
fn stays_open(claim: &Claim, tape: &Tape) {
    let verdict = judge(claim, tape);
    assert!(is_open(&verdict), "wanted no answer, got {verdict:?}");
}

fn seen(what: Value) -> Value {
    json!({"check":"seen","what":what,"times":{"at_least":1}})
}

/// The refused call of a text client that was replaced before.
fn old_client(tape: Tape, text: &str) -> Tape {
    tape.add(Event::Commit {
        field: Field::Terminal,
        text: text.into(),
        composing: true,
        accepted: false,
        via: None,
        client: Some(1),
        retired: true,
    })
}

fn old_mark(tape: Tape, text: &str) -> Tape {
    tape.add(Event::Mark {
        field: Field::Terminal,
        text: text.into(),
        selected: None,
        accepted: false,
        at: None,
        client: Some(1),
        retired: true,
    })
}

/// What a replaced text client still says is refused, and changes nothing.
#[test]
fn a_refused_call_of_an_old_client_changes_nothing() {
    let text = "今日";
    let marked = || start().mark(text, (2, 2)).paints(text, None).wait(200);
    let tables = [
        table(
            json!({"check":"painted_as_marked","field":"terminal"}),
            vec![
                ("a late confirmation", Pass, {
                    old_client(marked(), "古い")
                        .wait(300)
                        .commit(text, true, true)
                        .clears()
                }),
                ("a late mark", Pass, {
                    old_mark(marked(), "古い")
                        .wait(300)
                        .commit(text, true, true)
                        .clears()
                }),
            ],
        ),
        table(
            json!({"check":"kept","fact":"composition","across":{"is":"host","did":"popup"}}),
            vec![
                ("a late confirmation", Pass, {
                    old_client(marked().host("popup"), "古い")
                }),
                (
                    "a late mark",
                    Pass,
                    old_mark(marked().host("popup"), "古い"),
                ),
                (
                    "its own mark is refused",
                    Fail,
                    marked().host("popup").discard(),
                ),
            ],
        ),
    ];
    run(&tables);
    let typed = table(
        json!({"check":"each_press_once","min":2}),
        vec![
            (
                "between two keys",
                Pass,
                old_mark(start().types("a"), "古い").types("b"),
            ),
            (
                "a mark of its own",
                Pending,
                start().types("a").mark("あ", (1, 1)).types("b"),
            ),
        ],
    );
    run(&[typed]);
}

fn mark_at(tape: Tape, ms: u64, text: &str) -> Tape {
    let end = text.encode_utf16().count();
    tape.wait(ms).mark(text, (end, end))
}

/// The second key was let go this very moment: a receipt may still come.
fn rolled_only() -> Tape {
    mark_at(start(), 100, "k").up("k").up("a")
}

/// Two keys within a few milliseconds are two presses.
#[test]
fn a_hand_that_rolls_loses_no_press() {
    let check = json!({"check":"each_press_once","min":2,"composing":true});
    let rolled = |second: Option<&str>| {
        let tape = mark_at(start(), 100, "k");
        let tape = match second {
            Some(text) => mark_at(tape, 10, text),
            None => tape,
        };
        tape.up("k").up("a").wait(600)
    };
    let typed = |second: bool| {
        let tape = start().wait(100).commit("a", false, true).got_text("a");
        let tape = if second {
            tape.wait(5).commit("b", false, true).got_text("b")
        } else {
            tape
        };
        tape.up("a").up("b").wait(600)
    };
    let enter = |lost: bool| {
        let tape = start()
            .wait(100)
            .down("enter")
            .up("enter")
            .got_key("enter", KeyPhase::Down)
            .wait(500);
        let tape = if lost {
            tape
        } else {
            tape.commit("b", false, true).got_text("b")
        };
        tape.up("b").wait(600)
    };
    let table = table(
        check,
        vec![
            ("marks of both", Pass, rolled(Some("か"))),
            ("the second gave none", Fail, rolled(None)),
            ("letters of both", Pass, typed(true)),
            ("the second letter was lost", Fail, typed(false)),
            ("a receipt noted after the release", Pass, enter(false)),
            ("it stands for one press only", Fail, enter(true)),
            ("yebisu refused the first", Fail, {
                let refused = start().wait(100).commit("a", false, false);
                refused.up("a").types("b").wait(600)
            }),
            ("just let go", Pending, rolled_only()),
            (
                "Backspace is swallowed",
                Fail,
                start()
                    .types("ab")
                    .wait(300)
                    .key_event("backspace", KeyPhase::Down, Outcome::Swallowed)
                    .up("backspace")
                    .wait(600),
            ),
            (
                "the same letter again after yebisu dropped it",
                Pass,
                mark_at(mark_at(start(), 100, "あ").up("a").discard(), 300, "あ")
                    .up("a")
                    .wait(600),
            ),
            (
                // Live conversion marks the text once more by itself.
                "a second picture of the first press hides no lost one",
                Fail,
                mark_at(
                    mark_at(mark_at(start(), 100, "に"), 60, "二").up("n"),
                    1,
                    "二",
                )
                .wait(1000)
                .up("a")
                .wait(600),
            ),
            (
                "a commit and a new mark by one press, then a lost one",
                Fail,
                mark_at(start(), 100, "に")
                    .up("n")
                    .wait(200)
                    .commit("に", true, true)
                    .got_text("に")
                    .mark("k", (1, 1))
                    .up("k")
                    .wait(1000)
                    .up("a")
                    .wait(600),
            ),
        ],
    );
    run(&[table]);
}

/// A field of yebisu says what it holds a frame after the key: one press, told
/// twice. What it holds may be withheld, and Backspace finds an empty one.
#[test]
fn a_field_that_shows_its_text_later_hides_no_lost_press() {
    let field = |tape: Tape, key: &str| tape.key_event(key, KeyPhase::Down, Outcome::Field);
    let typed = |tape: Tape, letter: &str, all: &str| {
        field(tape.wait(90), letter)
            .add(Event::Commit {
                field: Field::Palette,
                text: letter.into(),
                composing: false,
                accepted: true,
                via: None,
                client: None,
                retired: false,
            })
            .wait(35)
            .screen("palette.query", json!(all))
            .up(letter)
    };
    let two = || typed(typed(start(), "a", "a"), "b", "ab");
    let erased = |query: &str, left: Option<&str>| {
        let tape = field(
            two().screen("palette.query", json!(query)).wait(300),
            "backspace",
        );
        let tape = match left {
            Some(left) => tape.wait(35).screen("palette.query", json!(left)),
            None => tape,
        };
        tape.up("backspace").wait(600)
    };
    run(&[table(
        json!({"check":"each_press_once","min":2,"composing":true}),
        vec![
            ("letters", Pass, two().wait(600)),
            (
                "the third is lost",
                Fail,
                field(two().wait(20), "c").up("c").wait(600),
            ),
            ("erased", Pass, erased("ab", Some("a"))),
            ("nothing was erased", Fail, erased("ab", None)),
            ("there was nothing to erase", Pass, erased("", None)),
            (
                "nobody knows what was erased",
                Pass,
                erased("withheld", None),
            ),
            (
                "Return runs the row",
                Pass,
                field(two().wait(300), "enter").up("enter").wait(600),
            ),
            (
                // That the palette opened is no text, and stands for no press.
                "the first letter after it opened is lost",
                Fail,
                field(
                    start()
                        .types("ab")
                        .wait(300)
                        .key_event("cmd-k", KeyPhase::Down, Outcome::Command("palette".into()))
                        .wait(35)
                        .screen("palette.query", json!(""))
                        .up("cmd-k")
                        .wait(300),
                    "c",
                )
                .up("c")
                .wait(600),
            ),
            (
                "the first letter after it closed is lost",
                Fail,
                field(two().wait(300), "enter")
                    .wait(35)
                    .screen("palette.query", Value::Null)
                    .up("enter")
                    .wait(300)
                    .up("c")
                    .wait(600),
            ),
        ],
    )]);
}

/// The owner picks another word the second time: nothing of it was lost.
#[test]
fn another_word_than_before_is_no_loss() {
    let same_again = json!({"check":"composition_discarded","field":"terminal","same_again":true});
    let marked = json!({"is":"marked","field":"terminal","refused_too":true});
    let claim = claim(json!([seen(marked)]), json!([same_again]));
    let dropped = || {
        start()
            .reading("はし")
            .mark("橋", (0, 1))
            .discard()
            .wait(500)
    };
    let other = dropped().reading("はし").mark("箸", (0, 1)).confirm("箸");
    stays_open(&claim, &other.wait(SETTLE + 1));
    let same = dropped().reading("はし").mark("橋", (0, 1)).confirm("橋");
    assert_eq!(judge(&claim, &same.wait(SETTLE + 1)), Verdict::Pass);
    // The old text comes late and is refused, as it has to be.
    let late = dropped().commit("橋", false, false).wait(500);
    let other = late.reading("はし").mark("箸", (0, 1)).confirm("箸");
    stays_open(&claim, &other.wait(SETTLE + 1));
    // yebisu refuses it for good: that is no hand that picks another word.
    let refused = dropped()
        .reading("はし")
        .mark("橋", (0, 1))
        .commit("橋", true, false)
        .up("enter")
        .wait(SETTLE + 1);
    let verdict = judge(&claim, &refused);
    assert!(matches!(verdict, Verdict::Fail { .. }), "{verdict:?}");
}

fn window() -> Tape {
    tape().window(1032.0, 1376.0, 60).begin().wait(300)
}

fn finger(tape: Tape, phase: yebisu_check::event::TouchPhase, y: f32) -> Tape {
    tape.touch(Pointer::Finger, phase, 250.0, y)
}

fn scrolled(tape: Tape, by: By, rows: f64) -> Tape {
    tape.add(Event::Scrolled {
        at: At {
            host: "h1".into(),
            pane: "p1".into(),
        },
        by,
        lines: (by == By::Host).then_some(rows),
        top: (by == By::App).then_some(rows),
    })
}

/// What is painted goes on; the hand and the hosts are quiet all the same.
#[test]
fn a_picture_keeps_no_note_waiting() {
    let record = |last: u64| {
        start()
            .types("d")
            .wait(600)
            .part("status_line", "h1", rect(0.0, 0.0, 9.0, 9.0))
            .wait(last)
    };
    run(&[table(
        json!({"check":"noted","name":"n","what":"received",
            "given":{"is":"any_key","origin":"hardware"}}),
        vec![
            ("quiet for long enough", Pass, record(500)),
            ("not yet", Pending, record(50)),
        ],
    )]);
}

/// The input method turns the clause back into its reading: nothing of that is
/// yebisu's, and it owes nothing for it.
#[test]
fn a_clause_that_the_input_method_changes_is_no_silence() {
    let edited = json!({"check":"clause_edited","field":"terminal"});
    let marked = json!({"is":"marked","field":"terminal","refused_too":true});
    let claim = claim(json!([seen(marked)]), json!([edited]));
    let clause = || start().reading("きょうは").clause("今日は日本語を", (3, 6));
    let reading = clause().mark("きょうはにほんごを", (9, 9)).up("backspace");
    stays_open(&claim, &reading.wait(SETTLE + 1));
    let nothing = clause().up("backspace").wait(SETTLE + 1);
    assert!(!is_open(&judge(&claim, &nothing)));
    let first = start()
        .reading("きょうは")
        .clause("今日は日本語を", (0, 3))
        .mark("日本語を", (0, 0))
        .up("backspace");
    assert_eq!(judge(&claim, &first), Verdict::Pass);
}

/// A throw: twenty rows under the finger, and `first` rows right after it.
fn throw(coast: &[f64]) -> Tape {
    let tape = finger(window(), Began, 300.0);
    let tape = scrolled(finger(tape.wait(95), Moved, 500.0), By::Host, 10.0);
    let tape = scrolled(finger(tape.wait(90), Ended, 700.0), By::Host, 10.0);
    coast
        .iter()
        .fold(tape, |tape, rows| scrolled(tape.wait(11), By::Host, *rows))
}

#[test]
fn a_throw_scrolls_as_far_as_the_finger_and_then_coasts() {
    let coast: Vec<f64> = (0..40).map(|step| 1.6 * 0.94_f64.powi(step)).collect();
    let back: Vec<f64> = coast.iter().map(|rows| -rows).collect();
    let cases = |how: &str, cases| table(json!({"check":"scrolls","how":how}), cases);
    let tables = [
        cases(
            "follows",
            vec![
                ("thrown", Pass, throw(&coast).wait(2000)),
                ("half of it was lost", Fail, {
                    let mut tape = throw(&coast).wait(2000);
                    tape = tape.without(|event| {
                        matches!(event, Event::Scrolled { lines: Some(lines), .. } if *lines == 10.0)
                    });
                    tape
                }),
            ],
        ),
        cases(
            "coasts",
            vec![
                ("thrown", Pass, throw(&coast).wait(2000)),
                ("it coasts the other way", Fail, throw(&back).wait(2000)),
            ],
        ),
    ];
    run(&tables);
}

/// On the iPad itself the text stops at the ends of the history.
#[test]
fn a_finger_that_goes_on_at_the_end_of_the_history_scrolls_nothing() {
    let pan = |tape: Tape, rows: f32, moved: f64, top: f64| {
        let mut tape = finger(tape, Began, 600.0);
        for part in 1..=10 {
            let part = part as f32 / 10.0;
            tape = finger(tape.wait(95), Moved, 600.0 + rows * 20.0 * part);
            tape = scrolled(tape, By::App, top - moved * f64::from(part));
        }
        finger(tape.wait(200), Ended, 600.0 + rows * 20.0).wait(2000)
    };
    let begin = || scrolled(window(), By::App, 500.0);
    let table = table(
        json!({"check":"scrolls","how":"follows"}),
        vec![
            (
                "back to the newest row and further",
                Pass,
                pan(pan(begin(), 10.0, 10.0, 500.0), -16.0, -10.0, 490.0),
            ),
            (
                "only half of the way back",
                Fail,
                pan(pan(begin(), 10.0, 10.0, 500.0), -16.0, -5.0, 490.0),
            ),
            (
                "the oldest row",
                Pending,
                pan(scrolled(window(), By::App, 4.0), 10.0, 4.0, 4.0),
            ),
            (
                "the first pan is lost at the newest row",
                Fail,
                pan(begin(), 10.0, 0.0, 500.0),
            ),
        ],
    );
    run(&[table]);
}

/// A finger on the sidebar scrolls the sidebar.
#[test]
fn a_finger_beside_the_terminal_scrolls_something_else() {
    let pan = |tape: Tape, x: f32, rows: f64| {
        let tape = tape.touch(Pointer::Finger, Began, x, 300.0).wait(900);
        let tape = tape.touch(Pointer::Finger, Moved, x, 500.0);
        scrolled(tape, By::Host, rows)
            .wait(300)
            .touch(Pointer::Finger, Ended, x, 500.0)
            .wait(2000)
    };
    run(&[table(
        json!({"check":"scrolls","how":"follows"}),
        vec![
            ("the sidebar", Pending, pan(window(), 20.0, 0.0)),
            (
                "the terminal too",
                Pass,
                pan(pan(window(), 20.0, 0.0), 250.0, 10.0),
            ),
            ("the terminal", Fail, pan(window(), 250.0, 0.0)),
        ],
    )]);
}

/// Herdr 1 is told to scroll, Herdr 2 is told nothing: one gesture may show both.
#[test]
fn each_herdr_scrolls_in_its_own_way() {
    let pan = |tape: Tape, step: &dyn Fn(Tape, f64) -> Tape| {
        let mut tape = finger(tape, Began, 300.0);
        for part in 1..=10 {
            let part = part as f32 / 10.0;
            tape = finger(tape.wait(95), Moved, 300.0 + 200.0 * part);
            tape = step(tape, f64::from(part));
        }
        finger(tape.wait(200), Ended, 500.0).wait(2000)
    };
    let second = |rows: f64| {
        move |tape: Tape, part: f64| {
            tape.add(Event::Scrolled {
                at: At {
                    host: "h2".into(),
                    pane: "p1".into(),
                },
                by: By::App,
                lines: None,
                top: Some(500.0 - rows * part),
            })
        }
    };
    let first = |tape: Tape, _| scrolled(tape, By::Host, 1.0);
    let both = |rows: f64| pan(pan(second(0.0)(window(), 0.0), &first), &second(rows));
    let table = table(
        json!({"check":"scrolls","how":"follows"}),
        vec![
            ("both", Pass, both(10.0)),
            ("the second one lost it", Fail, both(0.0)),
        ],
    );
    run(&[table]);
}

/// The finger that caught the text rests, and then pulls it on. Moves are
/// recorded every 100 ms, so the text goes on before the record says so.
#[test]
fn a_finger_that_rests_and_then_drags_has_caught_the_text() {
    let coast: Vec<f64> = (0..8).map(|step| 1.6 * 0.94_f64.powi(step)).collect();
    let caught = || finger(throw(&coast), Began, 400.0);
    let dragged = |rest: u64, early: bool| {
        let tape = caught().wait(rest);
        let tape = if early {
            scrolled(tape, By::Host, 1.0).wait(200)
        } else {
            tape
        };
        let tape = finger(tape, Moved, 404.0);
        let tape = scrolled(tape.wait(20), By::Host, 0.5);
        let tape = scrolled(tape.wait(30), By::Host, 1.0);
        finger(finger(tape.wait(50), Moved, 440.0).wait(50), Ended, 440.0).wait(1500)
    };
    let table = table(
        json!({"check":"scrolls","how":"caught"}),
        vec![
            ("caught, then dragged", Pass, dragged(500, false)),
            ("it went on meanwhile", Fail, dragged(300, true)),
        ],
    );
    run(&[table]);
}

/// The hand types into the old pane just before another one switches it.
#[test]
fn input_from_before_a_switch_belongs_to_the_old_pane() {
    let check = json!({"check":"during","from":{"is":"host","did":"focus_pane p2"},
        "checks":[{"check":"lands_in","at":"h1/p2"}]});
    let typed = |late: bool| {
        let tape = start().letter_down('a');
        let tape = if late {
            tape.host("focus_pane p2").got_text("a")
        } else {
            tape.got_text("a").host("focus_pane p2")
        };
        tape.up("a").into_pane("h1/p2").types("b")
    };
    let table = table(
        check,
        vec![
            ("before the switch", Pass, typed(false)),
            ("after it", Fail, typed(true)),
        ],
    );
    run(&[table]);
}

/// A record that does not say over which connection something came.
#[test]
fn an_unknown_connection_is_no_loss() {
    let claim = claim(
        json!([seen(json!({"is":"any_key","origin":"hardware"}))]),
        json!([{"check":"receives","stream":"ab","over":"new"}]),
    );
    stays_open(&claim, &start().types("ab").wait(SETTLE + 1));
    let lost = judge(
        &claim,
        &start().types("a").letter_down('b').wait(SETTLE + 1),
    );
    assert!(matches!(lost, Verdict::Fail { .. }), "{lost:?}");
}

/// A text that could name a saved host is withheld, and so decides nothing.
#[test]
fn a_withheld_text_decides_nothing() {
    let line = |text: &str| {
        start()
            .types("a")
            .part("status_line", text, rect(0.0, 0.0, 9.0, 9.0))
            .wait(SETTLE + 1)
    };
    let typed = json!({"is":"any_key","origin":"hardware","phase":"up"});
    let paused = json!({"is":"drawn","part":"status_line","contains":"paused"});
    for check in [
        json!({"check":"never","what":paused,"given":typed}),
        json!({"check":"seen","what":paused,"times":{"exactly":1}}),
        json!({"check":"follows","first":typed,"then":paused,"ms":1500}),
        json!({"check":"is","fact":{"drawn":"status_line"},"value":{"text":"paused"},"given":typed}),
    ] {
        let claim = claim(json!([seen(typed.clone())]), json!([check]));
        stays_open(&claim, &line("withheld"));
        let known = [judge(&claim, &line("paused")), judge(&claim, &line("h1"))];
        let passed = known
            .iter()
            .filter(|known| **known == Verdict::Pass)
            .count();
        let failed = known
            .iter()
            .filter(|known| matches!(known, Verdict::Fail { .. }))
            .count();
        assert_eq!((passed, failed), (1, 1), "{check}: {known:?}");
    }
    let fact = |value: &str| {
        let tape = start().types("a").screen("palette.query", json!(value));
        tape.wait(SETTLE + 1)
    };
    let opened = |address: &str| {
        let tape = start().types("a").add(Event::Opened {
            to: Opening::Browser,
            address: Some(address.into()),
            accepted: true,
        });
        tape.wait(SETTLE + 1)
    };
    let query = json!({"is":"screen","key":"palette.query","value":"paused"});
    let address = json!({"is":"opened","to":"browser","address":"paused"});
    for (what, record) in [(query, &fact as &dyn Fn(&str) -> Tape), (address, &opened)] {
        let never = json!({"check":"never","what":what,"given":typed});
        let claim = claim(json!([seen(typed.clone())]), json!([never]));
        stays_open(&claim, &record("withheld"));
        assert_eq!(judge(&claim, &record("h1")), Verdict::Pass);
        assert!(!is_open(&judge(&claim, &record("paused"))));
    }
    // Two withheld texts may be two texts.
    let line = json!({"drawn":"status_line"});
    let switch = json!({"is":"host","did":"popup"});
    let across = |before: &str, after: Option<&str>| {
        let painted =
            |tape: Tape, text: &str| tape.part("status_line", text, rect(0.0, 0.0, 9.0, 9.0));
        let tape = painted(start(), before).host("popup");
        let tape = match after {
            Some(text) => painted(tape, text),
            None => tape,
        };
        tape.types("a").wait(SETTLE + 1)
    };
    for check in [
        json!({"check":"kept","fact":line,"across":switch}),
        json!({"check":"is","fact":line,"as_before":switch,"given":switch}),
        json!({"check":"changed","fact":line,"across":switch}),
    ] {
        let claim = claim(json!([seen(typed.clone())]), json!([check]));
        stays_open(&claim, &across("withheld", Some("withheld")));
        stays_open(&claim, &across("withheld", None));
        assert!(
            !is_open(&judge(&claim, &across("h1", Some("h1")))),
            "{check}"
        );
    }
    let marked = json!({"check":"painted_as_marked","field":"terminal"});
    let before = tape()
        .mark("きょう", (3, 3))
        .part("composition", "withheld", drawn(0, 3))
        .begin()
        .wait(300)
        .up("k")
        .wait(300)
        .up("k");
    let table = table(marked, vec![("from before the gesture", Pending, before)]);
    run(&[table]);
}

/// The iPad sleeps in the middle, and the record's clock with it.
#[test]
fn a_sleep_between_two_keys_took_its_time() {
    let key = |chord: &str, phase: &str| json!({"is":"key","chord":chord,"phase":phase,"origin":"hardware"});
    let lasted = |limit: &str, ms: u64| {
        json!({"check":"seen","times":{"exactly":1},"what":{"is":"lasted","from":key("a","up"),
            "to":key("b","down"),limit:ms}})
    };
    let slept = |seconds: u64, known: bool| {
        let at = |ms: u64| known.then_some(1_800_000_000_000 + ms);
        start()
            .types("a")
            .add(Event::Lifecycle {
                phase: Phase::Background,
                utc: at(0),
            })
            .wait(1000)
            .add(Event::Lifecycle {
                phase: Phase::Active,
                utc: at(seconds * 1000),
            })
            .types("b")
    };
    let tables = [
        table(
            lasted("at_most", 5000),
            vec![
                ("a second", Pass, slept(1, true)),
                ("a minute", Pending, slept(60, true)),
                ("nobody knows", Pending, slept(1, false)),
            ],
        ),
        table(
            lasted("at_least", 50_000),
            vec![
                ("a second", Pending, slept(1, true)),
                ("a minute", Pass, slept(60, true)),
                ("nobody knows", Pending, slept(60, false)),
            ],
        ),
    ];
    run(&tables);
}

/// An effect that comes in the last moment came in time.
#[test]
fn the_last_moment_is_in_time() {
    let tab = json!({"is":"request","method":"tab.create"});
    let claim = claim(
        json!([seen(
            json!({"is":"key","chord":"cmd-t","phase":"up","origin":"hardware"})
        )]),
        json!([seen(tab)]),
    );
    let after = |ms: u64| {
        start()
            .key_event("cmd-t", KeyPhase::Down, Outcome::Command("new_tab".into()))
            .up("cmd-t")
            .wait(ms - 5)
            .request("tab.create", json!({}))
    };
    assert_eq!(judge(&claim, &after(SETTLE)), Verdict::Pass);
    let late = judge(&claim, &after(SETTLE + 1));
    assert!(matches!(late, Verdict::Fail { .. }), "{late:?}");
}

/// A release that the host notes after the next press was let go first.
#[test]
fn receipts_keep_their_own_kind() {
    let check = json!({"check":"each_press_once","min":1,"composing":true});
    let keyed = start()
        .wait(100)
        .commit("a", false, true)
        .got(Received::Key {
            chord: "a".into(),
            phase: KeyPhase::Down,
        })
        .up("a")
        .wait(600);
    let table = table(check, vec![("a letter that comes as a key", Pass, keyed)]);
    run(&[table]);
}

/// A limit itself is inside the limit.
#[test]
fn a_limit_is_still_within_it() {
    let popup = json!({"is":"host","did":"popup"});
    let focus = json!({"is":"host","did":"focus"});
    let after = |ms: u64| start().host("popup").wait(ms - 5).host("focus");
    let stalled = |ms: u64| start().host("popup").add(Event::Stall { ms });
    run(&[
        table(
            json!({"check":"follows","first":popup,"then":focus,"ms":1500}),
            vec![("just so", Pass, after(1500)), ("late", Fail, after(1501))],
        ),
        table(
            json!({"check":"no_stall","ms":100,"given":popup}),
            vec![
                ("just so", Pass, stalled(100)),
                ("longer", Fail, stalled(101)),
            ],
        ),
    ]);
}

/// The hand confirms the clause instead of deleting it, and gives up the next
/// text: both are its own doing.
#[test]
fn a_clause_that_is_confirmed_was_not_lost() {
    let confirmed = start()
        .reading("きょうは")
        .clause("今日は日本語を", (3, 6))
        .confirm("今日は日本語を")
        .mark("あ", (1, 1))
        .mark("", (0, 0))
        .up("escape");
    run(&[table(
        json!({"check":"clause_edited","field":"terminal"}),
        vec![("confirmed, then cancelled", Pending, confirmed)],
    )]);
}

/// A host may note the text a moment before the app notes the key.
#[test]
fn a_part_begins_with_what_its_key_gave() {
    let key = json!({"is":"any_key","origin":"hardware"});
    let each = |checks: Value| json!({"check":"during","from":key,"each":true,"times":{"exactly":2},"checks":checks});
    let letter = |tape: Tape, text: &str| {
        tape.wait(300)
            .got_text(text)
            .key_event("a", KeyPhase::Down, Outcome::InputMethod)
    };
    let release = |tape: Tape| tape.up("a").wait(300).got_key("a", KeyPhase::Up);
    let rolled = start().types("a").letter_down('a').got_text("a").up("a");
    let mut rolled = rolled.wait(600);
    for event in rolled.events.iter_mut().skip(5) {
        event.ms -= 90; // The next press, 15 ms after the last release.
    }
    run(&[
        table(
            each(
                json!([{"check":"never","what":{"is":"any_key","origin":"hardware","phase":"up"},
                "given":{"is":"start"}}]),
            ),
            vec![("the key before it goes up first", Fail, rolled.clone())],
        ),
        table(
            json!({"check":"during","from":{"is":"after","first":{"is":"any_key","origin":"hardware","phase":"up"},
                    "then":key},
                "until":{"is":"any_input"},
                "checks":[{"check":"never","what":{"is":"any_key","origin":"hardware","phase":"up"},
                    "given":{"is":"start"}}]}),
            vec![("that is not in the next part", Pass, rolled)],
        ),
        table(
            each(json!([{"check":"receives","stream":"a"}])),
            vec![
                ("noted before", Pass, letter(letter(start(), "a"), "a")),
                (
                    "one of them doubled",
                    Fail,
                    letter(letter(start(), "a"), "aa"),
                ),
            ],
        ),
        // A release belongs to the press before it.
        table(
            each(
                json!([{"check":"never","what":{"is":"key_received","phase":"up"},
                "given":{"is":"start"}}]),
            ),
            vec![(
                "released just before the second",
                Fail,
                release(start().letter_down('a').got_text("a")).letter_down('a'),
            )],
        ),
    ]);
}
