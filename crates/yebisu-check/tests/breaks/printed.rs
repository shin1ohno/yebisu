//! What a practice host printed: a finger on an address, the line under it, and what
//! many quick presses leave there.
use crate::support::{Table, Tape, Want::*, rect, table, tape};
use serde_json::{Value, json};
use yebisu_check::event::{Cells, Event, KeyPhase, Pointer, TouchPhase};

const ADDRESS: &str = "http://practice.invalid/a";
/// The address begins in column 4 and wraps behind column 19.
const LINE: &str = "見る http://practice.invalid/a です\nend";

fn start() -> Tape {
    tape()
        .window(1376.0, 1032.0, 42)
        .prints(LINE, 6, 2)
        .begin()
        .wait(300)
}

fn underlined(tape: Tape, cells: Vec<Cells>) -> Tape {
    tape.add(Event::Drawn {
        part: "underline".into(),
        field: None,
        text: None,
        on: None,
        rect: Some(rect(240.0, 170.0, 200.0, 20.0)),
        whole: true,
        covered: false,
        cells,
    })
}

fn addresses() -> Vec<Table> {
    let on =
        json!({"is":"touched","on":format!("text:{ADDRESS}"),"pointer":"finger","phase":"began"});
    let seen = json!({"check":"seen","what":on,"times":{"exactly":1}});
    let touch = |tape: Tape, row: u16, column: u16| {
        tape.on_cell(Pointer::Finger, TouchPhase::Began, row, column)
            .on_cell(Pointer::Finger, TouchPhase::Ended, row, column)
    };
    let hover = json!({"is":"touched","on":format!("text:{ADDRESS}"),"phase":"hover"});
    let cells = json!({"check":"on_cells","part":"underline","text":ADDRESS,"given":hover});
    let hovers = |tape: Tape| tape.on_cell(Pointer::Trackpad, TouchPhase::Hover, 6, 9);
    // Six columns are in front of it: 見る and a blank take five, the pane begins at 2.
    let right = || vec![Cells(6, 7, 21), Cells(7, 2, 11)];
    vec![
        table(
            seen,
            vec![
                ("on its first character", Pass, touch(start(), 6, 7)),
                (
                    "on its last one, a row further",
                    Pass,
                    touch(start(), 7, 11),
                ),
                ("before it", Pending, touch(start(), 6, 6)),
                ("behind it", Pending, touch(start(), 7, 12)),
                ("on another row", Pending, touch(start(), 8, 3)),
                ("twice", Fail, touch(touch(start(), 6, 9), 6, 9)),
                (
                    "it lies somewhere else by now",
                    Pending,
                    touch(start().prints(LINE, 20, 2), 6, 9),
                ),
                ("nothing was printed", Pending, touch(tape(), 6, 9)),
            ],
        ),
        table(
            cells,
            vec![
                (
                    "all of it and nothing else",
                    Pass,
                    underlined(hovers(start()), right()),
                ),
                (
                    "one cell too few",
                    Fail,
                    underlined(hovers(start()), vec![Cells(6, 7, 21), Cells(7, 2, 10)]),
                ),
                (
                    "one too many",
                    Fail,
                    underlined(hovers(start()), vec![Cells(6, 6, 21), Cells(7, 2, 11)]),
                ),
                (
                    "only its first row",
                    Fail,
                    underlined(hovers(start()), vec![Cells(6, 7, 21)]),
                ),
                ("no line", Pending, hovers(start())),
                ("no pointer", Pending, underlined(start(), right())),
            ],
        ),
    ]
}

/// The hand types `ab`, the chord and `c`; the host gets `came`.
fn run(came: &[&str]) -> Tape {
    let chord = "ctrl-enter";
    let tape = tape().wait(300).down("a").down("b").down(chord).down("c");
    came.iter().fold(tape, |tape, one| match *one {
        "chord" => tape.got_key(chord, KeyPhase::Down),
        text => tape.got_text(text),
    })
}

fn arrivals() -> Vec<Table> {
    let check = |what: &str| -> Value {
        json!({"check":"arrives","what":what,"min":1,"chord":"ctrl-enter"})
    };
    let good = || run(&["a", "b", "chord", "c"]);
    let none = || tape().wait(300).down("a").got_text("a");
    vec![
        table(
            check("complete"),
            vec![
                ("everything", Pass, good()),
                (
                    "another order is not its concern",
                    Pass,
                    run(&["b", "a", "chord", "c"]),
                ),
                (
                    "a letter is missing",
                    Fail,
                    run(&["a", "chord", "c"]).wait(2000),
                ),
                (
                    "the chord is missing",
                    Fail,
                    run(&["a", "b", "c"]).wait(2000),
                ),
                ("it may still come", Pending, run(&["a", "b"])),
                ("no chord was pressed", Pending, none()),
            ],
        ),
        table(
            check("in_order"),
            vec![
                ("everything", Pass, good()),
                (
                    "a missing letter is not its concern",
                    Pass,
                    run(&["a", "chord", "c"]).wait(2000),
                ),
                ("two are swapped", Fail, run(&["b", "a", "chord", "c"])),
                ("the chord overtakes", Fail, run(&["a", "chord", "b", "c"])),
                ("no chord was pressed", Pending, none()),
            ],
        ),
        table(
            check("chord_in_place"),
            vec![
                ("everything", Pass, good()),
                (
                    "letters that are swapped are not its concern",
                    Pass,
                    run(&["b", "a", "chord", "c"]),
                ),
                (
                    "it overtakes a letter",
                    Fail,
                    run(&["a", "chord", "b", "c"]),
                ),
                (
                    "a letter overtakes it",
                    Fail,
                    run(&["a", "b", "c", "chord"]),
                ),
                ("twice", Fail, run(&["a", "b", "chord", "chord", "c"])),
                ("missing", Fail, run(&["a", "b", "c"]).wait(2000)),
                ("no chord was pressed", Pending, none()),
            ],
        ),
    ]
}

/// A word comes letter by letter, or all at once.
fn words() -> Vec<Table> {
    let typed = json!({"is":"typed","text":"mikan","at":"h1/p1"});
    let letters =
        |tape: Tape, text: &str| text.chars().fold(tape, |t, c| t.got_text(&c.to_string()));
    let start = || tape().wait(300);
    vec![table(
        json!({"check":"seen","what":typed,"times":{"exactly":1}}),
        vec![
            ("letter by letter", Pass, letters(start(), "mikan")),
            ("in one piece", Pass, start().got_text("mikan")),
            ("behind something else", Pass, letters(start(), "a mikan")),
            ("a letter is missing", Pending, letters(start(), "mkan")),
            (
                "in another pane",
                Pending,
                letters(start().into_pane("h1/p2"), "mikan"),
            ),
            ("twice", Fail, letters(start(), "mikanmikan")),
            ("nothing", Pending, start()),
        ],
    )]
}

pub fn tables() -> Vec<Table> {
    [addresses(), arrivals(), words()]
        .into_iter()
        .flatten()
        .collect()
}
