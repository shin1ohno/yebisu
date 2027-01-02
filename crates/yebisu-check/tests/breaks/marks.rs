//! Marked text: the option "Candidate", other fields, text typed a second time,
//! late confirmations, clauses, and presses while it is open.
use crate::support::{AREA, CELL, Table, Tape, Want::*, drawn, table, tape};
use serde_json::json;
use yebisu_check::event::{Asker, Event, Field, KeyPhase, Outcome, Placement, Rect, Shape};

const TEXT: &str = "今日は日本語を入力する";

fn mark_in(tape: Tape, field: Field, text: &str, clause: (usize, usize)) -> Tape {
    tape.add(Event::Mark {
        field,
        text: text.into(),
        selected: Some(clause),
        accepted: true,
        at: Some(4),
        client: Some(1),
        retired: false,
    })
}

fn commit_in(tape: Tape, field: Field, text: &str) -> Tape {
    tape.add(Event::Commit {
        field,
        text: text.into(),
        composing: true,
        accepted: true,
        via: None,
        client: Some(1),
        retired: false,
    })
}

/// UIKit, or GPUI for a caret, asks about a range of `field`.
fn asks(
    tape: Tape,
    field: Option<Field>,
    range: (usize, usize),
    offered: Rect,
    shape: Option<Shape>,
) -> Tape {
    tape.add(Event::Candidate {
        range,
        offered,
        painted: Some(drawn(range.0, range.1)),
        area: AREA,
        field,
        shape,
        asked_by: if range.0 == range.1 {
            Asker::Gpui
        } else {
            Asker::Uikit
        },
    })
}

/// One cell where the clause begins.
fn caret_of(range: (usize, usize)) -> Rect {
    Rect {
        w: CELL,
        ..drawn(range.0, range.1)
    }
}

/// The caret stands behind the last cell of the row, as the Simulator had it on
/// 2027-01-01. yebisu offers the cell that is `cells` before the edge.
fn at_the_edge(tape: Tape, cells: u8) -> Tape {
    let edge = AREA.right();
    let end = TEXT.encode_utf16().count();
    let painted = Rect {
        x: edge,
        w: 0.0,
        ..drawn(end, end)
    };
    tape.add(Event::Candidate {
        range: (end, end),
        offered: Rect {
            x: edge - f32::from(cells) * CELL,
            w: CELL,
            ..painted
        },
        painted: Some(painted),
        area: AREA,
        field: Some(Field::Terminal),
        shape: Some(Shape::Clause),
        asked_by: Asker::Gpui,
    })
}

fn candidates() -> Vec<Table> {
    let marked = || tape().window(1032.0, 1376.0, 60).begin().mark(TEXT, (3, 7));
    let terminal = Some(Field::Terminal);
    let caret = |offered: Rect, shape| asks(marked(), terminal, (3, 7), offered, shape).wait(900);
    let find = |tape: Tape| mark_in(tape, Field::Find, TEXT, (3, 7));
    vec![
        table(
            json!({"check":"candidate_on_clause", "field":"terminal", "shape":"caret"}),
            vec![
                (
                    "a cell where the clause begins",
                    Pass,
                    caret(caret_of((3, 7)), Some(Shape::Caret)),
                ),
                // The recorder used to cut the painted clause to this width.
                (
                    "the whole clause is offered",
                    Fail,
                    caret(drawn(3, 7), Some(Shape::Caret)),
                ),
                (
                    "a cell where another clause begins",
                    Fail,
                    caret(caret_of((0, 3)), Some(Shape::Caret)),
                ),
                (
                    "the other option is in force",
                    Fail,
                    caret(drawn(3, 7), Some(Shape::Clause)),
                ),
                (
                    "an older record does not say which option was in force",
                    Pending,
                    marked()
                        .add(Event::Candidate {
                            range: (3, 7),
                            offered: caret_of((3, 7)),
                            painted: Some(caret_of((3, 7))),
                            area: AREA,
                            field: terminal,
                            shape: None,
                            asked_by: Asker::Uikit,
                        })
                        .wait(900),
                ),
                (
                    "nobody knows how wide a cell is",
                    Pending,
                    asks(
                        tape().mark(TEXT, (3, 7)),
                        terminal,
                        (3, 7),
                        caret_of((3, 7)),
                        Some(Shape::Caret),
                    )
                    .wait(900),
                ),
            ],
        ),
        table(
            json!({"check":"candidate_on_clause", "shape":"clause"}),
            vec![
                (
                    "all of the clause",
                    Pass,
                    caret(drawn(3, 7), Some(Shape::Clause)),
                ),
                (
                    "only its beginning",
                    Fail,
                    caret(caret_of((3, 7)), Some(Shape::Clause)),
                ),
                (
                    "and a caret behind the row's last cell, offered as that cell",
                    Pass,
                    asks(
                        at_the_edge(marked(), 1),
                        terminal,
                        (3, 7),
                        drawn(3, 7),
                        Some(Shape::Clause),
                    )
                    .wait(900),
                ),
                (
                    "and such a caret, offered a cell too far to the left",
                    Fail,
                    asks(
                        at_the_edge(marked(), 2),
                        terminal,
                        (3, 7),
                        drawn(3, 7),
                        Some(Shape::Clause),
                    )
                    .wait(900),
                ),
                ("no question", Pending, marked().wait(900)),
            ],
        ),
        table(
            json!({"check":"candidate_on_clause", "range":"whole"}),
            vec![
                (
                    "one clause that is all of it",
                    Pass,
                    asks(
                        tape().mark("今日", (0, 2)),
                        terminal,
                        (0, 2),
                        drawn(0, 2),
                        None,
                    )
                    .wait(900),
                ),
                (
                    "at the cursor",
                    Fail,
                    asks(
                        tape().mark("今日", (0, 2)),
                        terminal,
                        (0, 2),
                        drawn(3, 5),
                        None,
                    )
                    .wait(900),
                ),
                (
                    "a clause in the middle is not all of it",
                    Pending,
                    caret(drawn(3, 7), None),
                ),
            ],
        ),
        table(
            json!({"check":"candidate_on_clause", "range":"empty"}),
            vec![
                (
                    "the caret between two characters",
                    Pass,
                    asks(
                        tape().mark("きょう", (1, 1)),
                        terminal,
                        (1, 1),
                        caret_of((1, 1)),
                        None,
                    )
                    .wait(900),
                ),
                (
                    "the caret is offered at the end",
                    Fail,
                    asks(
                        tape().mark("きょう", (1, 1)),
                        terminal,
                        (1, 1),
                        caret_of((3, 3)),
                        None,
                    )
                    .wait(900),
                ),
                (
                    "at the end every place looks right",
                    Pending,
                    asks(
                        tape().mark("きょう", (3, 3)),
                        terminal,
                        (3, 3),
                        caret_of((3, 3)),
                        None,
                    )
                    .wait(900),
                ),
            ],
        ),
        table(
            json!({"check":"candidate_on_clause", "field":"find"}),
            vec![
                (
                    "in the field that was asked for",
                    Pass,
                    asks(find(tape()), Some(Field::Find), (3, 7), drawn(3, 7), None).wait(900),
                ),
                (
                    "the place of another field is not looked at",
                    Pass,
                    asks(
                        asks(find(tape()), terminal, (0, 3), drawn(5, 8), None),
                        Some(Field::Find),
                        (3, 7),
                        drawn(3, 7),
                        None,
                    )
                    .wait(900),
                ),
                (
                    "at the cursor of the terminal",
                    Fail,
                    asks(find(tape()), Some(Field::Find), (3, 7), drawn(20, 24), None).wait(900),
                ),
                (
                    "a record that does not name the field",
                    Pending,
                    asks(find(tape()), None, (3, 7), drawn(3, 7), None).wait(900),
                ),
                (
                    "marked in the terminal",
                    Pending,
                    asks(marked(), terminal, (3, 7), drawn(3, 7), None).wait(900),
                ),
            ],
        ),
    ]
}

/// A text, dropped for `why`.
fn dropped(why: &str) -> Tape {
    tape()
        .wait(300)
        .reading("へんかん")
        .mark("変換", (0, 2))
        .wait(300)
        .add(Event::Discard {
            field: Field::Terminal,
            why: why.into(),
        })
        .wait(700)
}

fn again(tape: Tape) -> Tape {
    tape.reading("へんかん").mark("変換", (0, 2))
}

fn copies() -> Vec<Table> {
    let boundary = || dropped("paste").got(yebisu_check::event::Received::Paste("clip".into()));
    vec![
        table(
            json!({"check":"composition_discarded", "field":"terminal", "same_again":true}),
            vec![
                (
                    "one copy, of the second one",
                    Pass,
                    again(dropped("reconnected")).confirm("変換").wait(2000),
                ),
                (
                    "both of them",
                    Fail,
                    again(dropped("reconnected"))
                        .confirm("変換")
                        .got_text("変換")
                        .wait(2000),
                ),
                (
                    "the old one, before the new marks",
                    Fail,
                    dropped("reconnected").got_text("変換"),
                ),
                (
                    "the late confirmation is taken, then the new one",
                    Fail,
                    again(
                        dropped("reconnected")
                            .commit("変換", false, true)
                            .got_text("変換"),
                    )
                    .confirm("変換"),
                ),
                (
                    "the new one is lost",
                    Fail,
                    again(dropped("reconnected"))
                        .wait(300)
                        .commit("変換", true, true)
                        .got_text("変")
                        .wait(3000),
                ),
                (
                    "nothing was typed again",
                    Pending,
                    dropped("reconnected").wait(5000),
                ),
                (
                    "another text was typed",
                    Pending,
                    dropped("reconnected")
                        .reading("ねこ")
                        .confirm("ねこ")
                        .wait(2000),
                ),
            ],
        ),
        table(
            json!({"check":"commits_arrive_once", "times":1}),
            vec![
                (
                    "the new text after a discard",
                    Pass,
                    dropped("pane changed").reading("ねこ").confirm("ねこ"),
                ),
                // It arrives once, and before the new one, so nothing else shows it.
                (
                    "the late confirmation of the dropped text",
                    Fail,
                    dropped("pane changed")
                        .commit("変換", false, true)
                        .got_text("変換")
                        .reading("ねこ")
                        .confirm("ねこ"),
                ),
                // The owner has not decided what it is there (p8r2-4.6).
                (
                    "the same after an explicit paste",
                    Pending,
                    boundary()
                        .commit("変換", false, true)
                        .got_text("変換")
                        .reading("ねこ")
                        .confirm("ねこ"),
                ),
                (
                    "a letter that the dropped text had begun with",
                    Pass,
                    tape()
                        .wait(300)
                        .mark("n", (1, 1))
                        .mark("に", (1, 1))
                        .discard()
                        .types("n")
                        .reading("ねこ")
                        .confirm("ねこ"),
                ),
                (
                    "a dropped text of one character",
                    Fail,
                    tape()
                        .wait(300)
                        .mark("字", (0, 1))
                        .discard()
                        .wait(500)
                        .commit("字", false, true)
                        .got_text("字"),
                ),
                (
                    "only the discard",
                    Pending,
                    dropped("pane changed").wait(4000),
                ),
            ],
        ),
        table(
            json!({"check":"composition_discarded", "field":"terminal"}),
            vec![
                ("nothing came", Pass, boundary().wait(900)),
                (
                    "a late confirmation after an explicit paste",
                    Pending,
                    boundary().commit("変換", false, true).got_text("変換"),
                ),
                (
                    "and after a switch",
                    Fail,
                    dropped("pane changed")
                        .commit("変換", false, true)
                        .got_text("変換"),
                ),
                (
                    "text that no confirmation explains, also after a paste",
                    Fail,
                    boundary().got_text("変換"),
                ),
                (
                    "the callback of an old client is refused",
                    Pass,
                    dropped("reconnected").add(Event::Commit {
                        field: Field::Terminal,
                        text: "変換".into(),
                        composing: false,
                        accepted: false,
                        via: None,
                        client: Some(1),
                        retired: true,
                    }),
                ),
                (
                    "a tap on the card is no new beginning",
                    Fail,
                    dropped("pane changed")
                        .add(Event::Touch {
                            phase: yebisu_check::event::TouchPhase::Began,
                            pointer: yebisu_check::event::Pointer::Finger,
                            x: 1.0,
                            y: 1.0,
                            cell: None,
                            button: None,
                            on: Some(yebisu_check::event::Over::Card),
                        })
                        .got_text("x"),
                ),
            ],
        ),
    ]
}

fn clauses() -> Vec<Table> {
    let start = || {
        tape()
            .wait(300)
            .reading("きょうはてんき")
            .mark("今日は天気が良い", (3, 6))
            .wait(700)
    };
    vec![
        table(
            json!({"check":"clause_edited", "field":"terminal", "change":"replaced"}),
            vec![
                (
                    "another word in its place",
                    Pass,
                    start().mark("今日は転機が良い", (3, 6)).up("space"),
                ),
                (
                    "a longer one",
                    Pass,
                    start().mark("今日はてんきが良い", (3, 7)).up("space"),
                ),
                (
                    "the clause before it changed too",
                    Fail,
                    start().mark("京は転機が良い", (2, 5)).up("space"),
                ),
                (
                    "what is behind it is gone",
                    Fail,
                    start().mark("今日は転機が", (3, 6)).up("space"),
                ),
                (
                    "Escape turns all of it back into its reading",
                    Pending,
                    start()
                        .up("escape")
                        .mark("きょうはてんきがいい", (10, 10))
                        .wait(2000),
                ),
                ("the whole composition was dropped", Fail, start().discard()),
                (
                    "another clause was selected",
                    Pending,
                    start().mark("今日は天気が良い", (0, 3)).up("left"),
                ),
                ("nothing was selected", Pending, tape().reading("きょう")),
                (
                    "the last clause, where the caret is anyway",
                    Pending,
                    tape()
                        .wait(300)
                        .mark("今日は天気", (3, 5))
                        .wait(700)
                        .mark("今日は転機", (3, 5))
                        .up("space"),
                ),
            ],
        ),
        table(
            json!({"check":"clause_edited", "field":"terminal", "change":"deleted", "caret":true}),
            vec![
                (
                    "a word, not an emoji",
                    Pass,
                    start().mark("今日は良い", (3, 3)).up("backspace"),
                ),
                (
                    "the caret jumps to the end",
                    Fail,
                    start().mark("今日は良い", (5, 5)).up("backspace"),
                ),
                (
                    "the rest is confirmed",
                    Fail,
                    start().commit("今日は良い", true, true).up("backspace"),
                ),
                ("nothing was deleted", Pending, start().wait(2000)),
            ],
        ),
        table(
            json!({"check":"clause_edited", "field":"terminal", "change":"deleted", "emoji":true}),
            vec![
                (
                    "a word does not show what an emoji does",
                    Pending,
                    start().mark("今日は良い", (3, 3)).up("backspace"),
                ),
                (
                    "an emoji",
                    Pass,
                    tape()
                        .mark("かな😀変換", (2, 4))
                        .mark("かな変換", (2, 2))
                        .up("backspace"),
                ),
                (
                    "half of it is left",
                    Fail,
                    tape()
                        .mark("かな😀変換", (2, 4))
                        .mark("かな\u{fffd}変換", (3, 3))
                        .up("backspace"),
                ),
            ],
        ),
    ]
}

fn fields() -> Vec<Table> {
    let find = || mark_in(tape().wait(300), Field::Find, "きょう", (3, 3));
    let software = || {
        tape()
            .wait(300)
            .mark("きょう", (3, 3))
            .wait(400)
            .keyboard(Placement::Docked)
    };
    vec![
        table(
            json!({"check":"composition_survives", "field":"find", "across":{"is":"keyboard","hardware":false}}),
            vec![
                (
                    "in the Find field",
                    Pass,
                    commit_in(
                        find().keyboard(Placement::Docked).wait(1500),
                        Field::Find,
                        "きょう",
                    ),
                ),
                (
                    "dropped",
                    Fail,
                    find().keyboard(Placement::Docked).add(Event::Discard {
                        field: Field::Find,
                        why: "unmarked".into(),
                    }),
                ),
                // Two fields used to be one fact.
                (
                    "only the terminal had marked text",
                    Pending,
                    software().wait(1500).confirm("きょう"),
                ),
            ],
        ),
        table(
            json!({"check":"composition_survives", "across":{"is":"keyboard","hardware":false}}),
            vec![
                (
                    "the hand goes on with the software keyboard, which shows no keys",
                    Pass,
                    software()
                        .wait(2500)
                        .mark("きょうは", (4, 4))
                        .confirm("きょうは"),
                ),
                (
                    "it changes as the keyboard goes",
                    Fail,
                    software().wait(200).mark("き", (1, 1)).wait(3000),
                ),
                ("no keyboard went", Pending, tape().mark("きょう", (3, 3))),
            ],
        ),
        table(
            json!({"check":"is", "fact":{"composition_in":"find"}, "value":["きょう",[3,3]],
                "given":{"is":"marked","field":"find"}}),
            vec![
                ("its own mark", Pass, find()),
                (
                    "a mark in the terminal does not hide it",
                    Pass,
                    find().mark("べつ", (2, 2)),
                ),
                (
                    "confirmed since",
                    Pending,
                    commit_in(find(), Field::Find, "きょう"),
                ),
            ],
        ),
    ]
}

fn presses() -> Vec<Table> {
    let start = || tape().wait(300);
    // Of a press under a composition only the release shows.
    let key = |tape: Tape, chord: &str, text: &str| {
        let end = text.encode_utf16().count();
        tape.wait(150).mark(text, (end, end)).up(chord)
    };
    let kana = || key(key(key(start(), "k", "k"), "a", "か"), "n", "かn");
    let check = json!({"check":"each_press_once", "min":3, "composing":true});
    vec![table(
        check,
        vec![
            ("a mark for each", Pass, kana()),
            (
                "a conversion marks twice and Return confirms",
                Pass,
                kana()
                    .wait(150)
                    .mark("缶", (1, 1))
                    .mark("缶", (0, 1))
                    .up("space")
                    .confirm("缶"),
            ),
            (
                "a finger that rests on a key",
                Pass,
                kana().wait(300).mark("かna", (3, 3)).wait(2000).up("a"),
            ),
            (
                "a chord at once behind them",
                Pass,
                kana().confirm("かn").presses("ctrl-enter"),
            ),
            (
                "letters in a field of yebisu",
                Pass,
                ["a", "b", "c"].iter().fold(start(), |tape, key| {
                    tape.wait(150)
                        .key_event(key, KeyPhase::Down, Outcome::Field)
                        .screen("palette.query", json!(key))
                        .up(key)
                }),
            ),
            (
                "the second press gave nothing",
                Fail,
                key(key(start(), "k", "k").wait(200).up("a"), "n", "kn").wait(500),
            ),
            (
                "yebisu refused the mark",
                Fail,
                kana()
                    .wait(150)
                    .add(Event::Mark {
                        field: Field::Terminal,
                        text: "かnい".into(),
                        selected: None,
                        accepted: false,
                        at: None,
                        client: None,
                        retired: false,
                    })
                    .up("i")
                    .wait(500),
            ),
            (
                "the key is swallowed",
                Fail,
                kana()
                    .confirm("かn")
                    .wait(300)
                    .key_event("enter", KeyPhase::Down, Outcome::Swallowed)
                    .up("enter")
                    .wait(500),
            ),
            (
                "an arrow that has nowhere to go, and a chord of yebisu",
                Pass,
                kana()
                    .wait(300)
                    .up("down")
                    .wait(300)
                    .key_event("cmd-t", KeyPhase::Down, Outcome::Command("new_tab".into()))
                    .up("t"),
            ),
            (
                "two presses",
                Pending,
                key(key(start(), "k", "k"), "a", "か"),
            ),
        ],
    )]
}

pub fn tables() -> Vec<Table> {
    [candidates(), copies(), clauses(), fields(), presses()]
        .into_iter()
        .flatten()
        .collect()
}
