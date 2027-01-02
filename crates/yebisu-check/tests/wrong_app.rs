//! What a wrong app leaves behind must not pass, and must not stay open either
//! when the hand did its part.
mod support;

use serde_json::{Value, json};
use support::{Table, Tape, Want::*, table, tape};
use yebisu_check::{
    catalog::Catalog,
    event::{
        By, Cells, Event, Field, KeyPhase, Outcome, Pointer, Received, Size, Spot,
        TouchPhase::{Began, Ended, Moved},
    },
    session::{Session, Standing},
};

fn start() -> Tape {
    tape().wait(300)
}

#[track_caller]
fn run(tables: &[Table]) {
    let wrong: Vec<String> = tables.iter().flat_map(Table::run).collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A late confirmation that comes while the hand types something new.
#[test]
fn a_dropped_text_that_comes_back_into_new_marks_is_found() {
    let replayed = |why: &str| {
        start()
            .reading("ふるい")
            .mark("古い", (0, 2))
            .add(Event::Discard {
                field: Field::Terminal,
                why: why.into(),
            })
            .wait(500)
            .mark("あ", (1, 1))
            .commit("古い", true, true)
            .got_text("古い")
    };
    let end = |tape: Tape| tape.reading("あた").confirm("あた");
    run(&[
        table(
            json!({"check":"commits_arrive_once","times":1}),
            vec![
                ("replayed", Fail, end(replayed("pane changed"))),
                // The owner has to say what it is after a Paste.
                ("after a paste", Pending, end(replayed("paste"))),
            ],
        ),
        table(
            json!({"check":"composition_discarded","field":"terminal","same_again":true}),
            vec![
                ("replayed", Fail, replayed("pane changed")),
                ("after a paste", Pending, replayed("paste").wait(3000)),
            ],
        ),
    ]);
}

/// UIKit confirms one text twice, and yebisu sends it twice.
#[test]
fn a_second_confirmation_of_the_same_marks_is_found() {
    let confirmed = |again: bool| {
        let tape = start().reading("へん").confirm("変");
        let tape = if again {
            tape.commit("変", true, true).got_text("変")
        } else {
            tape
        };
        tape.wait(2000)
    };
    run(&[table(
        json!({"check":"commits_arrive_once","times":1}),
        vec![
            ("once", Pass, confirmed(false)),
            ("twice", Fail, confirmed(true)),
        ],
    )]);
}

/// Whether the late confirmation is new input is open; that it came twice is not.
#[test]
fn an_open_decision_hides_no_other_fault() {
    let late = |twice: bool| {
        let tape = start()
            .reading("ふるい")
            .mark("古い", (0, 2))
            .add(Event::Discard {
                field: Field::Terminal,
                why: "paste".into(),
            })
            .wait(300)
            .commit("古い", false, true)
            .got_text("古い");
        let tape = if twice { tape.got_text("古い") } else { tape };
        tape.wait(2000).reading("あた").confirm("あた").wait(3000)
    };
    run(&[table(
        json!({"check":"commits_arrive_once","times":1}),
        vec![("once", Pending, late(false)), ("twice", Fail, late(true))],
    )]);
}

/// The switch came before any text was marked, so nothing had to go.
#[test]
fn a_switch_without_marked_text_proves_nothing_about_it() {
    let typed = |tape: Tape| {
        tape.mark("今日", (2, 2))
            .paints("今日", None)
            .wait(300)
            .commit("今日", true, true)
            .clears()
            .wait(300)
    };
    run(&[table(
        json!({"check":"painted_as_marked","field":"terminal",
            "gone_after":{"is":"host","did":"focus_pane p2"}}),
        vec![
            (
                "it came first",
                Pending,
                typed(start().host("focus_pane p2").wait(300)),
            ),
            (
                "it came last",
                Pending,
                typed(start()).host("focus_pane p2").wait(300),
            ),
        ],
    )]);
}

/// A part that the next one ended, although its own end never came.
#[test]
fn a_part_without_its_end_keeps_its_fault() {
    let key = |phase: &str| json!({"is":"key","chord":"a","phase":phase,"origin":"hardware"});
    let check = json!({"check":"during","from":key("down"),"until":key("up"),"each":true,
        "times":{"exactly":2},"checks":[{"check":"receives","stream":"a"}]});
    let two = |first: &str| {
        start()
            .letter_down('a')
            .got_text(first)
            .letter_down('a')
            .got_text("a")
            .up("a")
    };
    run(&[table(
        check,
        vec![("doubled", Fail, two("aa")), ("right", Pending, two("a"))],
    )]);
}

const BLOCK: &str = "abcdefgh";

fn block() -> Event {
    Event::Host {
        host: "h1".into(),
        did: "block".into(),
        spot: Some(Spot {
            pane: "p1".into(),
            row: 5,
            column: 0,
            columns: 20,
            text: None,
        }),
    }
}

fn highlight(tape: Tape, cells: Option<Cells>) -> Tape {
    tape.add(Event::Drawn {
        part: "highlight".into(),
        field: None,
        text: None,
        on: None,
        rect: cells.map(|_| support::rect(0.0, 0.0, 8.0, 20.0)),
        whole: true,
        covered: false,
        cells: cells.into_iter().collect(),
    })
}

fn select(tape: Tape) -> Tape {
    let tape = tape
        .on_cell(Pointer::Finger, Began, 5, 1)
        .on_cell(Pointer::Finger, Moved, 5, 3)
        .on_cell(Pointer::Finger, Ended, 5, 3)
        .add(Event::Selection {
            text: Some("bcd".into()),
            range: true,
        });
    highlight(tape, Some(Cells(5, 1, 3))).wait(300)
}

/// The highlight goes while the text stays selected.
#[test]
fn a_highlight_that_vanishes_is_missed() {
    let printed = || tape().add(block()).begin().wait(300);
    let ended = |tape: Tape| {
        tape.add(Event::Selection {
            text: None,
            range: false,
        })
    };
    run(&[table(
        json!({"check":"selects","pointer":"finger","block":BLOCK}),
        vec![
            ("selected", Pass, select(printed())),
            (
                "the highlight went by itself",
                Pending,
                highlight(select(printed()), None).wait(3000),
            ),
            (
                "the selection ended, and the highlight with it",
                Pass,
                ended(highlight(select(printed()), None)).wait(3000),
            ),
        ],
    )]);
}

/// What the hand did beside the text, and what was not copied.
#[test]
fn a_drag_that_leaves_the_block_says_nothing() {
    let printed = || tape().add(block()).begin().wait(300);
    let below = printed()
        .on_cell(Pointer::Finger, Began, 5, 1)
        .on_cell(Pointer::Finger, Ended, 6, 3)
        .add(Event::Selection {
            text: Some("bcdefgh".into()),
            range: true,
        });
    let copied = |clipboard: Value| json!({"check":"selects","pointer":"finger","block":BLOCK,"clipboard":clipboard});
    run(&[
        table(
            copied(Value::Null),
            vec![(
                "one row below it",
                Pending,
                highlight(below, Some(Cells(5, 1, 7))).wait(3000),
            )],
        ),
        table(
            copied(json!("lines")),
            vec![("nothing was copied", Pending, select(printed()).wait(3000))],
        ),
    ]);
}

/// Half of the screen, a place in the terminal, and a name nobody knows.
#[test]
fn a_place_is_judged_by_both_sides() {
    let given = json!({"is":"host","did":"popup"});
    let window = |width: f32, height: f32| {
        start()
            .add(Event::Geometry {
                width,
                height,
                columns: 80,
                rows: 40,
                terminal: support::AREA,
                screen: Some(Size {
                    w: 1376.0,
                    h: 1032.0,
                }),
                cell: None,
            })
            .host("popup")
    };
    let full = json!({"check":"is","fact":"full_screen","value":true,"given":given});
    let inside = json!({"check":"placed","part":"caret","inside":"terminal","given":given});
    let always = json!({"check":"placed","part":"caret","inside":"terminal","given":given,
        "always":true});
    let caret =
        |x: f32| window(1376.0, 1032.0).part("caret", "", support::rect(x, 60.0, 2.0, 20.0));
    let named = json!({"check":"is","fact":{"drawn":"caret"},"value":{"glow":true},"given":given});
    run(&[
        table(
            full,
            vec![
                ("all of it", Pass, window(1376.0, 1032.0)),
                ("half as wide", Pending, window(688.0, 1032.0)),
                ("half as high", Pending, window(1376.0, 516.0)),
            ],
        ),
        table(
            inside,
            vec![
                ("in it", Pass, caret(300.0)),
                ("beside it", Pending, caret(20.0)),
            ],
        ),
        table(
            always,
            vec![
                ("in it", Pass, caret(300.0).wait(300)),
                ("beside it for a moment so far", Pending, caret(20.0)),
                ("beside it", Fail, caret(20.0).wait(300)),
            ],
        ),
        table(named, vec![("no such name", Pending, caret(300.0))]),
    ]);
}

/// Names that say whose event it is: the pane under the finger, the host that
/// counted a connection, who scrolled.
#[test]
fn what_another_one_did_does_not_count() {
    let once = |what: Value| json!({"check":"seen","what":what,"times":{"exactly":1}});
    let tap = start().on_cell(Pointer::Finger, Began, 5, 1);
    let scroll = |by: By, host: &str| {
        start().add(Event::Scrolled {
            at: support::at(&format!("{host}/p1")),
            by,
            lines: Some(1.0),
            top: Some(1.0),
        })
    };
    let told = json!({"is":"scrolled","by":"host","host":"h1"});
    let came = |host: &str| {
        start()
            .add(Event::Received {
                at: support::at(&format!("{host}/p1")),
                what: Received::Text("a".into()),
                bytes: None,
                link: Some(4),
            })
            .host("popup")
    };
    let counted = json!({"check":"is","fact":{"connection":"h1"},"value":4,
        "given":{"is":"host","did":"popup"}});
    run(&[
        table(
            once(json!({"is":"touched","on":"pane:p1"})),
            vec![("its own cell", Pass, tap.clone())],
        ),
        table(
            once(json!({"is":"touched","on":"pane:p2"})),
            vec![("the cell of another pane", Pending, tap)],
        ),
        table(
            once(told),
            vec![
                ("this host", Pass, scroll(By::Host, "h1")),
                ("the other host", Pending, scroll(By::Host, "h2")),
                ("the app", Pending, scroll(By::App, "h1")),
            ],
        ),
        table(
            counted,
            vec![
                ("this host", Pass, came("h1")),
                ("the other host", Pending, came("h2")),
            ],
        ),
    ]);
}

/// The text lags behind: too early to say whether it follows.
#[test]
fn a_pan_is_judged_once_its_last_step_had_time() {
    let pan = |wait: u64| {
        tape()
            .window(1032.0, 1376.0, 60)
            .begin()
            .touch(Pointer::Finger, Began, 300.0, 300.0)
            .wait(900)
            .touch(Pointer::Finger, Ended, 300.0, 500.0)
            .wait(wait)
    };
    run(&[table(
        json!({"check":"scrolls","how":"follows"}),
        vec![
            ("at once", Pending, pan(50)),
            ("lost", Fail, pan(2000)),
            (
                "it comes long after the finger",
                Fail,
                pan(200)
                    .add(Event::Scrolled {
                        at: support::at("h1/p1"),
                        by: By::Host,
                        lines: Some(10.0),
                        top: None,
                    })
                    .wait(2000),
            ),
        ],
    )]);
}

/// How a session with this one claim stands after the record.
fn standing(check: &Value, tape: Tape) -> Standing {
    let claims = json!([{"items":["i/1"],"say":"x","source":"hand","checks":[check]}]);
    let mut session = Session::new(catalog(claims), 0);
    for event in tape.events {
        if !matches!(event.event, Event::Gesture { .. }) {
            session.push(event.event, event.ms);
        }
    }
    session.standing()
}

/// A check of single keys says nothing about a paste among them.
#[test]
fn a_paste_among_the_keys_is_stray() {
    let check = json!({"check":"each_press_once","min":2});
    assert_eq!(standing(&check, start().types("ab")), Standing::Settled);
    let pasted = start().types("ab").got(Received::Paste("x".into()));
    assert_eq!(standing(&check, pasted), Standing::Failed);
}

/// A part that ends with the next of the same kind is not over at once.
#[test]
fn a_part_from_one_switch_to_the_next_is_all_between_them() {
    let popup = json!({"is":"host","did":"popup"});
    let check = json!({"check":"during","from":popup,"until":popup,
        "checks":[{"check":"receives","stream":"a"}]});
    let typed = |text: &str| start().host("popup").types(text).host("popup");
    run(&[table(
        check,
        vec![
            ("typed between them", Pass, typed("a")),
            ("something else", Fail, typed("b")),
            ("no second one", Pending, start().host("popup").types("a")),
        ],
    )]);
}

/// A part without an end holds what comes in it, and nothing from before.
#[test]
fn an_open_part_asks_for_its_own_input_only() {
    let check = json!({"check":"during","from":{"is":"host","did":"popup"},
        "checks":[{"check":"receives","stream":"b"}]});
    let standing = |tape: Tape| standing(&check, tape);
    assert_eq!(
        standing(start().host("popup").types("b")),
        Standing::Settled
    );
    let early = start().types("a").wait(500).host("popup").types("b");
    assert_eq!(standing(early), Standing::Failed);
}

fn catalog(claims: Value) -> Catalog {
    let text = json!({"id": "c", "stages": [{"id": "s", "title": "s", "setup": []}],
        "gestures": [{"id": "g", "stage": "s", "title": "g", "steps": ["."], "seconds": 5,
            "claims": claims}]});
    match Catalog::parse(&text.to_string()) {
        Ok(catalog) => catalog,
        Err(error) => panic!("{error}"),
    }
}

/// The host prints the text while the app arranges the gesture.
#[test]
fn a_block_printed_before_the_turn_is_still_there() {
    let claims = json!([{"items":["i/1"],"say":"x","source":"hand",
        "checks":[{"check":"selects","pointer":"finger","block":BLOCK}]}]);
    let mut session = Session::new(catalog(claims), 0);
    session.push(block(), 100);
    session.hand_over();
    for event in select(start()).events {
        if !matches!(event.event, Event::Gesture { .. }) {
            session.push(event.event, 1000 + event.ms);
        }
    }
    session.due(9000);
    assert_eq!(
        session.standing(),
        Standing::Settled,
        "{:?}",
        session.progress()
    );
}

/// A host names its size and its count of connections in one request; a later
/// one names the size alone.
#[test]
fn a_new_size_does_not_hide_the_connection() {
    let given = json!({"is":"any_key","origin":"hardware"});
    let is =
        |fact: Value, value: Value| json!({"check":"is","fact":fact,"value":value,"given":given});
    let claims = json!([{"items":["i/1"],"say":"x","source":"hand","checks":[
        is(json!({"connection":"h1"}), json!(3)), is(json!({"host_size":"h1"}), json!([90, 20]))]}]);
    let mut session = Session::new(catalog(claims), 0);
    let request = |method: &str, args: Value| Event::Request {
        host: "h1".into(),
        method: method.into(),
        target: None,
        args: args.as_object().cloned().unwrap_or_default(),
    };
    session.push(
        request("attach", json!({"link":3,"columns":80,"rows":24})),
        50,
    );
    session.push(request("resize", json!({"columns":90,"rows":20})), 60);
    session.hand_over();
    session.push(
        Event::Key {
            phase: KeyPhase::Down,
            chord: "cmd-t".into(),
            origin: yebisu_check::event::Origin::Hardware,
            outcome: Outcome::Swallowed,
            usage: None,
            characters: None,
        },
        500,
    );
    assert_eq!(
        session.standing(),
        Standing::Settled,
        "{:?}",
        session.progress()
    );
}

/// After a relaunch the app is on the screen, whatever the last thing was that
/// the process before it was told.
#[test]
fn silence_after_a_relaunch_counts() {
    let claims = json!([{"items":["i/1"],"say":"x","source":"hand",
        "only_if":[{"check":"seen","what":{"is":"relaunched"},"times":{"at_least":1}}],
        "checks":[{"check":"seen","what":{"is":"link","state":"connected"},"times":{"at_least":1}}]}]);
    let mut session = Session::new(catalog(claims), 0);
    let away = Event::Lifecycle {
        phase: yebisu_check::event::Phase::Background,
        utc: None,
    };
    session.push(Event::Launch { pid: 1 }, 1);
    session.hand_over();
    session.push(away, 100);
    session.due(60_000);
    assert_eq!(session.standing(), Standing::Open);
    session.push(Event::Launch { pid: 2 }, 61_000);
    session.due(70_000);
    assert_eq!(session.standing(), Standing::Failed);
}

/// Backspace on a clause takes what stands beside it along.
#[test]
fn a_deleted_clause_that_takes_its_neighbour_along_is_found() {
    let text = "今日は日本語を";
    let pressed = |rest: &str, caret: usize| {
        start()
            .reading("きょうは")
            .clause(text, (3, 6))
            .mark(rest, (caret, caret))
            .up("backspace")
            .wait(3000)
    };
    run(&[table(
        json!({"check":"clause_edited","field":"terminal","change":"deleted"}),
        vec![
            ("only the clause", Pass, pressed("今日はを", 3)),
            ("the rest of the text too", Fail, pressed("今日は", 3)),
            (
                "the input method shows the reading again",
                Pending,
                pressed("きょうはにほんごを", 9),
            ),
        ],
    )]);
}

fn parse(only_if: Value, checks: Value, beside: Value) -> Result<Catalog, String> {
    let mut claims = vec![json!({"items":["i/1"],"say":"x","source":"hand",
        "only_if":only_if,"checks":checks})];
    claims.extend(beside.as_array().cloned().unwrap_or_default());
    let text = json!({"id": "c", "stages": [{"id": "s", "title": "s", "setup": []}],
        "gestures": [{"id": "g", "stage": "s", "title": "g", "steps": ["."], "seconds": 5,
            "claims": claims}]});
    Catalog::parse(&text.to_string()).map_err(|error| error.to_string())
}

fn seen(what: Value) -> Value {
    json!({"check":"seen","what":what,"times":{"at_least":1}})
}

/// A claim that waits for yebisu before it looks stays open when yebisu does
/// not come, whichever word names the moment.
#[test]
fn every_word_that_names_a_moment_is_a_condition() {
    let asked = json!({"is":"request","method":"tab.create"});
    let frame = json!({"is":"frame"});
    for check in [
        json!({"check":"follows","first":asked,"then":frame}),
        json!({"check":"kept","fact":"focus","across":asked}),
        json!({"check":"changed","fact":"frame","across":asked}),
        json!({"check":"moved","fact":"rows","fewer":true,"across":asked}),
    ] {
        assert!(
            parse(json!([]), json!([check]), json!([])).is_err(),
            "{check}"
        );
        let noticed = json!([{"items":["i/2"],"say":"y","source":"hand",
            "checks":[{"check":"follows","first":{"is":"key","chord":"cmd-t","origin":"hardware"},
                "then":asked}]}]);
        let beside = parse(json!([]), json!([check]), noticed);
        assert!(beside.is_ok(), "{check}: {beside:?}");
    }
}

/// What a fact is compared with may be yebisu's too.
#[test]
fn a_condition_does_not_hide_yebisu_behind_a_comparison() {
    let given = json!({"is":"any_key","origin":"hardware"});
    let input = json!([{"check":"receives","stream":"x"}]);
    for condition in [
        json!({"check":"is","fact":"orientation","same_as":{"screen":"layout.space"},"given":given}),
        json!({"check":"is","fact":"orientation","as_before":{"is":"frame"},"given":given}),
    ] {
        assert!(
            parse(json!([condition]), input.clone(), json!([])).is_err(),
            "{condition}"
        );
    }
}

/// Two claims that each wait for what the other one notices.
#[test]
fn conditions_in_a_circle_notice_nothing() {
    let palette = json!({"is":"drawn","part":"palette"});
    let row = json!({"is":"drawn","part":"palette.row:a"});
    let other = |only_if: Value| {
        json!([{"items":["i/2"],"say":"y","source":"hand",
            "only_if":only_if,"checks":[seen(palette.clone())]}])
    };
    let one = |beside: Value| {
        parse(
            json!([seen(palette.clone())]),
            json!([seen(row.clone())]),
            beside,
        )
    };
    assert!(one(other(json!([seen(row.clone())]))).is_err());
    let hand = json!({"is":"key","chord":"cmd-k","origin":"hardware"});
    assert!(one(other(json!([seen(hand)]))).is_ok());
}

/// A part of its own needs `each`.
#[test]
fn several_parts_without_each_are_refused() {
    let key = json!({"is":"any_key","origin":"hardware"});
    let during = |each: bool, times: Value| {
        json!([{"check":"during","from":key,"each":each,"times":times,
            "checks":[{"check":"lands_in","at":"h1/p1"}]}])
    };
    for times in [json!({"exactly":2}), json!({"at_least":2})] {
        assert!(parse(json!([]), during(false, times.clone()), json!([])).is_err());
        assert!(parse(json!([]), during(true, times), json!([])).is_ok());
    }
    assert!(parse(json!([]), during(false, json!({"exactly":1})), json!([])).is_ok());
}

/// The host was never told a size, whichever side of the comparison it is on.
#[test]
fn a_missing_side_of_a_comparison_is_missing() {
    let given = json!({"is":"rotated"});
    for (fact, other) in [
        (json!({"host_size":"h1"}), json!("size")),
        (json!("size"), json!({"host_size":"h1"})),
    ] {
        let claims = json!([{"items":["i/1"],"say":"x","source":"hand",
            "checks":[{"check":"is","fact":fact,"same_as":other,"given":given}]}]);
        let mut session = Session::new(catalog(claims), 0);
        for event in tape().portrait().landscape().events {
            if !matches!(event.event, Event::Gesture { .. }) {
                session.push(event.event, event.ms);
            }
        }
        session.due(60_000);
        assert_eq!(session.standing(), Standing::Failed, "{fact} {other}");
    }
}
