//! What is painted against what is marked, and where.
use crate::support::{Table, Tape, Want::*, drawn, painted, rect, table, tape};
use serde_json::json;
use yebisu_check::event::{Event, Placement, Rect};

const TEXT: &str = "今日は日本語を";

fn composition() -> Vec<Table> {
    let start = || tape().wait(300);
    // Marked and painted, a clause selected and painted, confirmed and gone.
    let marked = || {
        start()
            .mark("きょう", (3, 3))
            .paints("きょう", None)
            .wait(300)
            .mark(TEXT, (3, 7))
    };
    let whole = || marked().paints(TEXT, Some((3, 7))).wait(300);
    vec![
        table(
            json!({"check":"painted_as_marked", "field":"terminal"}),
            vec![
                (
                    "painted, confirmed, gone",
                    Pass,
                    whole().commit(TEXT, true, true).clears().wait(500),
                ),
                (
                    "painted, dropped, gone",
                    Pass,
                    whole().discard().clears().wait(500),
                ),
                (
                    "one clause that is all of it need not stand out",
                    Pass,
                    start()
                        .mark("今日", (0, 2))
                        .paints("今日", None)
                        .wait(200)
                        .commit("今日", true, true)
                        .clears(),
                ),
                (
                    "a field whose clause never stands out",
                    Pass,
                    marked()
                        .paints(TEXT, None)
                        .wait(300)
                        .commit(TEXT, true, true)
                        .clears(),
                ),
                (
                    "marked and never painted",
                    Fail,
                    start().mark("きょう", (3, 3)).wait(300),
                ),
                ("the old text is still painted", Fail, marked().wait(300)),
                (
                    "the old clause is still highlighted",
                    Fail,
                    whole().mark(TEXT, (0, 3)).wait(300),
                ),
                (
                    "a ghost of it after the discard",
                    Fail,
                    whole().discard().wait(300),
                ),
                (
                    "the clause stays when the text is gone",
                    Fail,
                    whole().discard().wait(10).gone("composition").wait(300),
                ),
                (
                    "painted under a sheet",
                    Fail,
                    start()
                        .mark("きょう", (3, 3))
                        .add(
                            match painted("composition", Some("きょう"), Some(drawn(0, 3))) {
                                Event::Drawn {
                                    part, text, rect, ..
                                } => Event::Drawn {
                                    part,
                                    text,
                                    rect,
                                    covered: true,
                                    field: None,
                                    on: None,
                                    whole: true,
                                    cells: Vec::new(),
                                },
                                other => other,
                            },
                        )
                        .wait(300),
                ),
                ("still marked", Pending, whole()),
                (
                    "the painted text was withheld",
                    Pending,
                    start()
                        .mark("きょう", (3, 3))
                        .part("composition", "withheld", drawn(0, 3))
                        .wait(300)
                        .commit("きょう", true, true)
                        .clears()
                        .wait(300),
                ),
                (
                    "scrolled out of its field",
                    Fail,
                    start()
                        .mark("きょう", (3, 3))
                        .part("composition", "きょう", rect(240.0, 100.0, 0.0, 20.0))
                        .wait(300),
                ),
                (
                    "the frame is on its way",
                    Pending,
                    start().mark("きょう", (3, 3)).wait(50),
                ),
                ("nothing was marked", Pending, start().types("abc")),
            ],
        ),
        table(
            json!({"check":"painted_as_marked", "field":"terminal",
                "gone_after":{"is":"host","did":"focus_pane p2"}}),
            vec![
                (
                    "gone with its pane",
                    Pass,
                    whole().host("focus_pane p2").clears().discard().wait(300),
                ),
                (
                    "it follows into the new pane",
                    Fail,
                    whole().host("focus_pane p2").wait(300).discard().clears(),
                ),
                (
                    "no switch",
                    Pending,
                    whole().commit(TEXT, true, true).clears(),
                ),
            ],
        ),
    ]
}

const WINDOW: (f32, f32) = (1032.0, 1376.0);

fn keyboard(tape: Tape, top: f32) -> Tape {
    let (placement, frame) = if top < WINDOW.1 {
        (Placement::Docked, rect(0.0, top, WINDOW.0, WINDOW.1 - top))
    } else {
        (Placement::Hidden, Rect::default())
    };
    tape.add(Event::Keyboard {
        placement,
        frame,
        hardware: false,
        language: None,
    })
}

fn bar(tape: Tape, y: f32) -> Tape {
    tape.part("edit_bar", "", rect(300.0, y, 400.0, 48.0))
}

fn places() -> Vec<Table> {
    let window = || {
        keyboard(tape().window(WINDOW.0, WINDOW.1, 60), 2000.0)
            .begin()
            .wait(300)
    };
    let above = json!({"check":"placed", "part":"edit_bar", "above":"keyboard", "inside":"window",
        "given":{"is":"keyboard","placement":"docked"}});
    let always = json!({"check":"placed", "part":"edit_bar", "above":"keyboard", "always":true,
        "given":{"is":"keyboard","placement":"docked"}});
    let gap = json!({"check":"placed", "part":"status_line", "above":"key_row", "gap":1.0,
        "given":{"is":"keyboard","placement":"docked"}});
    let clear = json!({"check":"placed", "part":"palette.field", "clear_of":"keyboard",
        "given":{"is":"keyboard","placement":"floating"}});
    let line = |tape: Tape, bottom: f32| {
        tape.part("key_row", "", rect(0.0, 1000.0, WINDOW.0, 50.0))
            .part(
                "status_line",
                "h1",
                rect(0.0, bottom - 24.0, WINDOW.0, 24.0),
            )
            .wait(300)
    };
    let float = |tape: Tape, frame: Rect| {
        tape.add(Event::Keyboard {
            placement: Placement::Floating,
            frame,
            hardware: false,
            language: None,
        })
        .part("palette.field", "", rect(200.0, 300.0, 600.0, 40.0))
        .wait(300)
    };
    vec![
        table(
            above,
            vec![
                ("above it", Pass, bar(keyboard(window(), 1000.0), 900.0)),
                (
                    "it moves up a moment later",
                    Pass,
                    bar(keyboard(bar(window(), 1200.0), 1000.0).wait(200), 900.0),
                ),
                (
                    "under the keyboard",
                    Pending,
                    bar(keyboard(window(), 1000.0), 980.0).wait(9000),
                ),
                ("no keyboard came", Pending, bar(window(), 900.0)),
            ],
        ),
        table(
            always,
            vec![
                (
                    "in every frame",
                    Pass,
                    bar(keyboard(window(), 1200.0), 1100.0)
                        .wait(200)
                        .add(Event::Stall { ms: 60 }),
                ),
                (
                    "the keyboard rises and the bar follows in the same frame",
                    Pass,
                    bar(keyboard(bar(window(), 1100.0), 1000.0), 900.0).wait(300),
                ),
                (
                    "covered for a moment while the keyboard rises",
                    Fail,
                    bar(keyboard(bar(window(), 1100.0), 1000.0).wait(200), 900.0),
                ),
                (
                    "gone for a moment",
                    Fail,
                    bar(
                        bar(keyboard(window(), 1000.0), 900.0)
                            .gone("edit_bar")
                            .wait(200),
                        900.0,
                    ),
                ),
                ("no keyboard", Pending, bar(window(), 900.0).wait(300)),
            ],
        ),
        table(
            gap,
            vec![
                (
                    "right above it",
                    Pass,
                    line(keyboard(window(), 1050.0), 999.5),
                ),
                (
                    "a band between the two",
                    Pending,
                    line(keyboard(window(), 1050.0), 940.0),
                ),
                (
                    "behind it",
                    Pending,
                    line(keyboard(window(), 1050.0), 1030.0),
                ),
            ],
        ),
        table(
            clear,
            vec![
                (
                    "beside it",
                    Pass,
                    float(window(), rect(600.0, 900.0, 320.0, 260.0)),
                ),
                (
                    "under it",
                    Pending,
                    float(window(), rect(600.0, 200.0, 320.0, 260.0)),
                ),
                // UIKit gave no frame for it: nothing says that it is clear.
                (
                    "nobody knows where the keyboard is",
                    Pending,
                    float(window(), Rect::default()),
                ),
            ],
        ),
    ]
}

pub fn tables() -> Vec<Table> {
    composition().into_iter().chain(places()).collect()
}
