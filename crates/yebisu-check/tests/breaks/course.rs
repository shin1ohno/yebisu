//! A value over time: at a moment, between bounds, growing, faster; and the facts
//! that no single event carries.
use crate::support::{Table, Tape, Want::*, rect, table, tape};
use serde_json::{Value, json};
use yebisu_check::event::{Event, KeyPhase, Phase, Placement, WITHHELD};

fn docked(tape: Tape) -> Tape {
    tape.keyboard(Placement::Docked)
}

/// The row of keys, with so many of them painted and seen.
fn key_row(tape: Tape, keys: usize) -> Tape {
    (0..keys).fold(tape, |tape, key| {
        let at = rect(40.0 * key as f32, 700.0, 40.0, 44.0);
        tape.part(&format!("key_row:{key}"), "k", at)
    })
}

/// Right is held: an arrow every `slow` ms, then the finger leaves the key and they
/// come every `fast` ms.
fn arrows(slow: u64, fast: u64) -> Tape {
    let arrows = |tape: Tape, pause: u64| {
        (0..4).fold(tape, |tape, _| {
            tape.wait(pause).got_key("right", KeyPhase::Down)
        })
    };
    let tape = arrows(tape().wait(300), slow).host("left the key");
    arrows(tape, fast)
}

pub fn tables() -> Vec<Table> {
    let start = || tape().wait(300);
    let turned = json!({"is":"rotated"});
    let was_docked = json!({"check":"was","fact":"keyboard","value":"docked","moment":turned});
    let heard = |tape: Tape, count: u64| tape.screen("mode.heard.h1", json!(count));
    let away = json!({"is":"lifecycle","phase":"background"});
    let back = json!({"is":"lifecycle","phase":"active"});
    let grows = json!({"check":"grows","fact":{"screen":"mode.heard.h1"},"gap_ms":5000,
        "given":away,"until":back});
    let trip = |counts: &[(u64, u64)]| {
        let tape = heard(start(), 3).lifecycle(Phase::Background);
        let tape = counts.iter().fold(tape, |tape, (pause, count)| {
            heard(tape.wait(*pause), *count)
        });
        tape.wait(900).lifecycle(Phase::Active)
    };
    let high = |tape: Tape, h: f32| {
        tape.wait(300).add(Event::Geometry {
            width: 1133.0,
            height: 744.0,
            columns: 100,
            rows: 10,
            terminal: rect(200.0, 50.0, 800.0, h),
            screen: None,
            cell: None,
        })
    };
    let japanese = json!({"is":"keyboard","placement":"docked"});
    let least =
        json!({"check":"between","fact":"terminal_height","at_least":206.0,"given":japanese});
    let menus = |tape: Tape, count: u64| tape.screen("mode.native_menus", json!(count));
    let finger = |phase: &str| json!({"is":"touched","pointer":"finger","phase":phase});
    let none = json!({"check":"between","fact":{"screen":"mode.native_menus"},"at_most":0.0,
        "given":finger("began"),"until":finger("ended")});
    let held = |tape: Tape, count: u64| {
        use yebisu_check::event::{Pointer::Finger, TouchPhase::*};
        menus(tape.touch(Finger, Began, 500.0, 300.0).wait(600), count)
            .touch(Finger, Ended, 500.0, 300.0)
    };
    let fifteen = json!({"check":"is","fact":{"painted":"key_row:*"},"value":15,"given":japanese});
    let rows = |tape: Tape, rows: Value, selected: Value| {
        tape.screen("palette.rows", rows)
            .screen("palette.selected_id", selected)
    };
    let end = json!({"check":"is","fact":{"screen":"palette.selected_id"},
        "same_as":{"last_of":"palette.rows"},"given":{"is":"key","chord":"end"}});
    let first = json!({"check":"is","fact":{"screen":"palette.selected_id"},
        "same_as":{"first_of":"palette.rows"},"given":{"is":"key","chord":"end"}});
    let listed = || json!(["next_pane", "find", "close_pane"]);
    let joined = json!({"check":"joined_emoji","fact":{"screen":"palette.query"},
        "given":{"is":"any_key","origin":"hardware"}});
    let query = |text: &str| start().down("a").screen("palette.query", json!(text));
    vec![
        table(
            was_docked,
            vec![
                (
                    "docked before the turn",
                    Pass,
                    docked(start().portrait())
                        .landscape()
                        .keyboard(Placement::Hidden),
                ),
                (
                    "split before it, docked after",
                    Fail,
                    docked(start().portrait().keyboard(Placement::Split).landscape()),
                ),
                ("no turn", Pending, docked(start().portrait())),
                ("nobody knows", Pending, start().portrait().landscape()),
            ],
        ),
        table(
            grows,
            vec![
                (
                    "every second",
                    Pass,
                    trip(&[(1000, 4), (1000, 5), (1000, 6)]),
                ),
                (
                    "once it paused for too long",
                    Fail,
                    trip(&[(1000, 4), (6000, 5), (900, 6)]),
                ),
                ("it stopped", Fail, trip(&[(1000, 4), (1000, 4), (5000, 4)])),
                ("it began anew", Fail, trip(&[(1000, 4), (1000, 1)])),
                (
                    "the app stayed",
                    Pending,
                    heard(heard(start(), 3).wait(1000), 4),
                ),
                (
                    "it is still away",
                    Pending,
                    heard(heard(start(), 3).lifecycle(Phase::Background).wait(1000), 4),
                ),
            ],
        ),
        table(
            least,
            vec![
                (
                    "high enough all the time",
                    Pass,
                    high(docked(high(start(), 300.0)), 210.0),
                ),
                (
                    "for a moment too low",
                    Fail,
                    high(high(docked(high(start(), 300.0)), 190.0), 210.0),
                ),
                ("too low from the start", Fail, docked(high(start(), 190.0))),
                ("before the keyboard", Pending, high(start(), 190.0)),
            ],
        ),
        table(
            none,
            vec![
                (
                    "no menu while the finger is down",
                    Pass,
                    held(menus(start(), 0), 0),
                ),
                ("one comes", Fail, held(menus(start(), 0), 1)),
                (
                    "after the lift it may",
                    Pass,
                    menus(held(menus(start(), 0), 0), 1),
                ),
                ("no finger", Pending, menus(start(), 1)),
            ],
        ),
        table(
            fifteen,
            vec![
                ("all of them", Pass, docked(key_row(start(), 15))),
                ("one is missing", Pending, docked(key_row(start(), 14))),
                (
                    "one is gone again",
                    Pending,
                    docked(key_row(start(), 15)).gone("key_row:3"),
                ),
                ("no row at all", Pending, docked(start())),
            ],
        ),
        table(
            end,
            vec![
                (
                    "the last",
                    Pass,
                    rows(start().down("end"), listed(), json!("close_pane")),
                ),
                (
                    "the one before it",
                    Pending,
                    rows(start().down("end"), listed(), json!("find")),
                ),
                (
                    "no list",
                    Pending,
                    rows(start().down("end"), json!([]), json!("find")),
                ),
            ],
        ),
        table(
            first,
            vec![
                (
                    "the first",
                    Pass,
                    rows(start().down("end"), listed(), json!("next_pane")),
                ),
                (
                    "the last",
                    Pending,
                    rows(start().down("end"), listed(), json!("close_pane")),
                ),
            ],
        ),
        table(
            json!({"check":"faster","what":{"is":"key_received","chord":"right"},
                "across":{"is":"host","did":"left the key"}}),
            vec![
                ("it quickens", Pass, arrows(200, 60)),
                ("it keeps its pace", Fail, arrows(200, 200)),
                ("it slows down", Fail, arrows(60, 200)),
                ("the finger stays on the key", Pending, {
                    (0..8).fold(start(), |tape, _| {
                        tape.wait(90).got_key("right", KeyPhase::Down)
                    })
                }),
            ],
        ),
        table(
            joined,
            vec![
                ("joined", Pass, query("👩\u{200d}🏫")),
                ("with a tone", Pass, query("👩🏽\u{200d}🏫")),
                ("with a sign", Pass, query("🙋\u{200d}♀\u{fe0f}")),
                ("two beside each other", Pending, query("👩🏫")),
                ("cut after the joiner", Pending, query("👩\u{200d}")),
                ("something behind it", Pending, query("👩\u{200d}🏫a")),
                ("one of two", Pending, query("👩\u{200d}🏫👩\u{200d}🏫")),
                ("withheld", Pending, query(WITHHELD)),
            ],
        ),
        // The text of a part, whatever its place.
        table(
            json!({"check":"kept","fact":{"text":"status_detail"},
                "across":{"is":"any_key","origin":"hardware"}}),
            vec![
                (
                    "it only moved",
                    Pass,
                    start()
                        .part(
                            "status_detail",
                            "Text input paused",
                            rect(0.0, 0.0, 90.0, 20.0),
                        )
                        .presses("a")
                        .part(
                            "status_detail",
                            "Text input paused",
                            rect(0.0, 9.0, 90.0, 20.0),
                        ),
                ),
                (
                    "another text",
                    Fail,
                    start()
                        .part(
                            "status_detail",
                            "Text input paused",
                            rect(0.0, 0.0, 90.0, 20.0),
                        )
                        .presses("a")
                        .part("status_detail", "Ready", rect(0.0, 0.0, 90.0, 20.0)),
                ),
                (
                    "no key",
                    Pending,
                    start().part("status_detail", "Ready", rect(0.0, 0.0, 9.0, 9.0)),
                ),
            ],
        ),
    ]
}
