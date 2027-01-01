//! Marked text, its clause and the candidate window.
//!
//! The sentence is 今日は|日本語を|入力する; its middle clause is 3..7.
use crate::support::{AREA, Table, Tape, Want::*, drawn, table, tape};
use serde_json::json;
use yebisu_check::event::{Event, Field, KeyPhase, Outcome, Rect};

const TEXT: &str = "今日は日本語を入力する";
const MIDDLE: (usize, usize) = (3, 7);

fn converted() -> Tape {
    tape()
        .wait(300)
        .reading("きょうは")
        .wait(200)
        .mark(TEXT, (0, 3))
        .clause(TEXT, MIDDLE)
}

/// The cursor cell: where a terminal without marked text would put it.
fn cursor() -> Rect {
    drawn(0, 0)
}

pub fn tables() -> Vec<Table> {
    let start = || tape().wait(300);
    let from_portrait = || {
        tape()
            .window(1032.0, 1376.0, 60)
            .begin()
            .wait(300)
            .mark(TEXT, (0, 3))
            .clause(TEXT, MIDDLE)
    };
    vec![
        table(
            json!({"check":"middle_clause", "field":"terminal"}),
            vec![
                ("the middle one", Pass, converted()),
                ("the first one", Pending, start().mark(TEXT, (0, 3))),
                ("the last one", Pending, start().mark(TEXT, (7, 11))),
                ("a caret in the middle", Pending, start().mark(TEXT, (3, 3))),
                (
                    "in another field",
                    Pending,
                    start().add(Event::Mark {
                        field: Field::Find,
                        text: TEXT.into(),
                        selected: Some(MIDDLE),
                        accepted: true,
                        at: None,
                        client: None,
                        retired: false,
                    }),
                ),
            ],
        ),
        table(
            json!({"check":"candidate_on_clause"}),
            vec![
                ("asked for and drawn there", Pass, converted().confirm(TEXT)),
                (
                    "UIKit asks about other ranges too",
                    Pass,
                    converted().asks(0, 11).asks(11, 11).confirm(TEXT),
                ),
                (
                    "a caret drawn as a line and offered as a cell",
                    Pass,
                    converted()
                        .add(Event::Candidate {
                            range: (11, 11),
                            offered: drawn(11, 11),
                            painted: Some(Rect {
                                w: 0.0,
                                ..drawn(11, 11)
                            }),
                            area: AREA,
                            asked_by: yebisu_check::event::Asker::Uikit,
                            field: None,
                            shape: None,
                        })
                        .confirm(TEXT),
                ),
                (
                    "only the first character of the clause",
                    Fail,
                    start()
                        .mark(TEXT, MIDDLE)
                        .asks_and_gets(3, 7, drawn(3, 4))
                        .wait(500),
                ),
                (
                    "at the cursor instead",
                    Fail,
                    start()
                        .mark(TEXT, MIDDLE)
                        .asks_and_gets(3, 7, cursor())
                        .wait(500),
                ),
                (
                    "at the end of the text instead",
                    Fail,
                    start()
                        .mark(TEXT, MIDDLE)
                        .asks_and_gets(3, 7, drawn(11, 11))
                        .wait(500),
                ),
                (
                    "right once, wrong the next time",
                    Fail,
                    converted().asks_and_gets(3, 7, cursor()).wait(500),
                ),
                (
                    "wrong, and right only half a second later",
                    Fail,
                    converted()
                        .asks_and_gets(3, 7, cursor())
                        .wait(500)
                        .asks(3, 7),
                ),
                (
                    "wrong for one drawing",
                    Pass,
                    converted()
                        .asks_and_gets(3, 7, cursor())
                        .wait(30)
                        .asks(3, 7)
                        .confirm(TEXT),
                ),
                (
                    "wrong, and another range is right afterwards",
                    Fail,
                    converted()
                        .asks_and_gets(3, 7, cursor())
                        .asks(0, 3)
                        .wait(500),
                ),
                (
                    "drawn without any height",
                    Pending,
                    start().mark(TEXT, MIDDLE).add(Event::Candidate {
                        range: MIDDLE,
                        offered: Rect {
                            h: 0.0,
                            ..drawn(3, 7)
                        },
                        painted: Some(Rect {
                            h: 0.0,
                            ..drawn(3, 7)
                        }),
                        area: AREA,
                        asked_by: yebisu_check::event::Asker::Uikit,
                        field: None,
                        shape: None,
                    }),
                ),
                (
                    "wrong just now",
                    Pending,
                    converted().asks_and_gets(3, 7, cursor()),
                ),
                (
                    "outside the drawing area",
                    Fail,
                    start()
                        .mark(TEXT, MIDDLE)
                        .add(Event::Candidate {
                            range: MIDDLE,
                            offered: Rect {
                                x: AREA.right() + 40.0,
                                ..drawn(3, 7)
                            },
                            painted: None,
                            area: AREA,
                            asked_by: yebisu_check::event::Asker::Uikit,
                            field: None,
                            shape: None,
                        })
                        .wait(500),
                ),
                (
                    "UIKit asked about the first clause only",
                    Pending,
                    start()
                        .mark(TEXT, MIDDLE)
                        .asks(0, 3)
                        .wait(900)
                        .confirm(TEXT),
                ),
                (
                    "the next clause was looked at, and UIKit asked about the old one",
                    Pending,
                    converted()
                        .mark("今日は日本語を入力する。", (7, 11))
                        .asks(3, 7)
                        .wait(900),
                ),
                (
                    "the last clause proves nothing",
                    Pending,
                    start().mark(TEXT, (7, 11)).asks(7, 11),
                ),
                (
                    "never drawn",
                    Pending,
                    start()
                        .mark(TEXT, MIDDLE)
                        .add(Event::Candidate {
                            range: MIDDLE,
                            offered: drawn(3, 7),
                            painted: None,
                            area: AREA,
                            asked_by: yebisu_check::event::Asker::Uikit,
                            field: None,
                            shape: None,
                        })
                        .wait(900),
                ),
                (
                    "nobody converted",
                    Pending,
                    start().reading("きょうは").asks(4, 4),
                ),
            ],
        ),
        table(
            json!({"check":"candidate_on_clause", "after":{"is":"rotated"}}),
            vec![
                (
                    "asked again in both orientations",
                    Pass,
                    from_portrait()
                        .landscape()
                        .asks(3, 7)
                        .portrait()
                        .asks(3, 7)
                        .confirm(TEXT),
                ),
                (
                    "the old place after the turn",
                    Fail,
                    from_portrait()
                        .landscape()
                        .asks_and_gets(3, 7, drawn(20, 24))
                        .wait(500),
                ),
                (
                    "turned back before UIKit asked",
                    Pending,
                    from_portrait()
                        .window(1376.0, 1032.0, 42)
                        .window(1032.0, 1376.0, 60)
                        .asks(3, 7)
                        .confirm(TEXT),
                ),
                (
                    "confirmed after the turn before UIKit asked",
                    Pending,
                    from_portrait().landscape().confirm(TEXT),
                ),
                (
                    "asked in landscape only",
                    Pending,
                    from_portrait()
                        .landscape()
                        .asks(3, 7)
                        .portrait()
                        .wait(900)
                        .confirm(TEXT),
                ),
                ("not turned", Pending, from_portrait().confirm(TEXT)),
            ],
        ),
        table(
            json!({"check":"candidate_on_clause", "after":{"is":"turned","to":"landscape"}}),
            vec![
                (
                    "asked again in landscape",
                    Pass,
                    from_portrait().landscape().asks(3, 7).confirm(TEXT),
                ),
                (
                    "asked again only after turning back",
                    Pending,
                    from_portrait()
                        .landscape()
                        .portrait()
                        .asks(3, 7)
                        .confirm(TEXT),
                ),
                (
                    "at the cursor in landscape",
                    Fail,
                    from_portrait()
                        .landscape()
                        .asks_and_gets(3, 7, cursor())
                        .wait(500),
                ),
                (
                    "turned to portrait only",
                    Pending,
                    from_portrait().confirm(TEXT),
                ),
            ],
        ),
        table(
            json!({"check":"candidate_on_clause", "edge":240.0}),
            vec![
                (
                    "near the edge",
                    Pass,
                    start()
                        .mark(TEXT, (3, 7))
                        .wait(100)
                        .mark(TEXT, (34, 38))
                        .add(Event::Commit {
                            field: Field::Terminal,
                            text: String::new(),
                            composing: true,
                            accepted: true,
                            client: None,
                            retired: false,
                            via: None,
                        })
                        .clause(&"字".repeat(45), (34, 38)),
                ),
                (
                    "past the edge",
                    Fail,
                    start()
                        .mark(&"字".repeat(60), (48, 52))
                        .asks(48, 52)
                        .wait(500),
                ),
                ("far from the edge", Pending, converted()),
            ],
        ),
        table(
            json!({"check":"stays_marked", "field":"terminal"}),
            vec![
                ("until it was confirmed", Pass, converted().confirm(TEXT)),
                (
                    "deleted by the hand and typed again",
                    Pass,
                    start()
                        .reading("か")
                        .mark("", (0, 0))
                        .reading("かな")
                        .confirm("かな"),
                ),
                ("dropped on the way", Fail, converted().discard()),
                (
                    "refused",
                    Fail,
                    start().add(Event::Mark {
                        field: Field::Terminal,
                        text: "か".into(),
                        selected: None,
                        accepted: false,
                        at: None,
                        client: None,
                        retired: false,
                    }),
                ),
                (
                    "the confirmation was refused",
                    Fail,
                    converted().commit(TEXT, true, false),
                ),
                ("not confirmed", Pending, converted()),
                ("typed without marking", Pending, start().types("abc")),
            ],
        ),
        table(
            json!({"check":"composition_survives", "across":{"is":"rotated"}, "times":2}),
            vec![
                (
                    "there and back",
                    Pass,
                    from_portrait().landscape().portrait().confirm(TEXT),
                ),
                (
                    "UIKit marks the same text again",
                    Pass,
                    from_portrait()
                        .landscape()
                        .mark(TEXT, MIDDLE)
                        .portrait()
                        .confirm(TEXT),
                ),
                (
                    "the hand moves the clause afterwards",
                    Pass,
                    from_portrait()
                        .landscape()
                        .portrait()
                        .wait(1500)
                        .mark(TEXT, (7, 11))
                        .up("right")
                        .confirm(TEXT),
                ),
                (
                    "emptied by the turn",
                    Fail,
                    from_portrait().landscape().mark("", (0, 0)),
                ),
                (
                    "dropped by the turn",
                    Fail,
                    from_portrait().landscape().discard().portrait(),
                ),
                (
                    "another clause by itself",
                    Fail,
                    from_portrait()
                        .landscape()
                        .wait(1500)
                        .mark(TEXT, (0, 3))
                        .wait(1500),
                ),
                (
                    "another clause by itself while the hand touches the glass",
                    Fail,
                    from_portrait()
                        .landscape()
                        .wait(1500)
                        .tap()
                        .mark(TEXT, (0, 3))
                        .wait(1500),
                ),
                (
                    "another clause just now, perhaps by a key still held",
                    Pending,
                    from_portrait()
                        .landscape()
                        .portrait()
                        .wait(1500)
                        .mark(TEXT, (0, 3))
                        .wait(200)
                        .commit(TEXT, true, true),
                ),
                (
                    "back to its reading by itself",
                    Fail,
                    from_portrait()
                        .landscape()
                        .wait(1500)
                        .mark("きょうはにほんごを", (9, 9))
                        .wait(1500),
                ),
                (
                    "the confirmation was refused",
                    Fail,
                    from_portrait()
                        .landscape()
                        .portrait()
                        .commit(TEXT, true, false),
                ),
                (
                    "typed again after it was lost",
                    Fail,
                    from_portrait()
                        .landscape()
                        .discard()
                        .portrait()
                        .mark(TEXT, MIDDLE)
                        .confirm(TEXT),
                ),
                (
                    "turned once",
                    Pending,
                    from_portrait().landscape().confirm(TEXT),
                ),
                (
                    "not confirmed",
                    Pending,
                    from_portrait().landscape().portrait(),
                ),
                (
                    "turned after the confirmation",
                    Pending,
                    from_portrait().confirm(TEXT).landscape().portrait(),
                ),
            ],
        ),
        table(
            json!({"check":"composition_discarded", "field":"terminal"}),
            vec![
                (
                    "gone, and only new text arrives",
                    Pass,
                    start()
                        .reading("ふるい")
                        .mark("古い文", (0, 3))
                        .host("focus_pane p2")
                        .discard()
                        .into_pane("h1/p2")
                        .commit("古い文", true, false)
                        .presses("enter")
                        .tap()
                        .mark("新しい", (0, 3))
                        .confirm("新しい"),
                ),
                (
                    "new text that begins like the old one, in pieces",
                    Pass,
                    start()
                        .mark("古", (0, 1))
                        .mark("古い文", (0, 3))
                        .discard()
                        .tap()
                        .mark("古風だ", (0, 3))
                        .commit("古風だ", true, true)
                        .got_text("古")
                        .got_text("風だ"),
                ),
                (
                    "the old text arrives late",
                    Fail,
                    start()
                        .mark("古い文", (0, 3))
                        .discard()
                        .into_pane("h1/p2")
                        .got_text("古い文"),
                ),
                (
                    "in pieces, and after the tap",
                    Fail,
                    start()
                        .mark("古い文", (0, 3))
                        .discard()
                        .tap()
                        .into_pane("h1/p2")
                        .got_text("古い")
                        .got_text("文"),
                ),
                (
                    "its reading arrives with the new text",
                    Fail,
                    start()
                        .reading("ふるい")
                        .discard()
                        .tap()
                        .mark("新しい", (0, 3))
                        .confirm("ふるい新しい"),
                ),
                (
                    "the late confirmation is accepted",
                    Fail,
                    start()
                        .mark("古い文", (0, 3))
                        .discard()
                        .commit("古い文", false, true),
                ),
                (
                    "converted once more and accepted",
                    Fail,
                    start()
                        .mark("古い文", (0, 3))
                        .discard()
                        .commit("旧い文", false, true),
                ),
                (
                    "refused marked text is no new beginning",
                    Fail,
                    start()
                        .mark("古い文", (0, 3))
                        .discard()
                        .add(Event::Mark {
                            field: Field::Terminal,
                            text: "古い文".into(),
                            selected: None,
                            accepted: false,
                            at: None,
                            client: None,
                            retired: false,
                        })
                        .got_text("x"),
                ),
                (
                    "some other text without the hand",
                    Fail,
                    start().mark("古い文", (0, 3)).discard().got_text("x"),
                ),
                (
                    "confirmed in time",
                    Pending,
                    start().mark("古い文", (0, 3)).confirm("古い文"),
                ),
                ("nothing was marked", Pending, start().types("ab").discard()),
            ],
        ),
        table(
            json!({"check":"cancelled_by", "field":"terminal", "chord":"escape"}),
            vec![
                (
                    "Escape cancels, the next one is the terminal's",
                    Pass,
                    start()
                        .reading("けす")
                        .mark("", (0, 0))
                        .up("escape")
                        .wait(500)
                        .presses("escape"),
                ),
                (
                    "UIKit reports it as an empty confirmation, after a quick tap",
                    Pass,
                    start().reading("けす").up("escape").commit("", true, false),
                ),
                (
                    "the text reached the host",
                    Fail,
                    start()
                        .reading("けす")
                        .mark("", (0, 0))
                        .got_text("けす")
                        .up("escape"),
                ),
                (
                    "a part of it came before",
                    Fail,
                    start()
                        .reading("けす")
                        .got_text("け")
                        .mark("", (0, 0))
                        .up("escape"),
                ),
                (
                    "the same Escape reached the terminal",
                    Fail,
                    start()
                        .reading("けす")
                        .mark("", (0, 0))
                        .down("escape")
                        .got_key("escape", KeyPhase::Down)
                        .up("escape"),
                ),
                (
                    "Escape went to the terminal and the text stayed",
                    Fail,
                    start()
                        .reading("けす")
                        .down("escape")
                        .got_key("escape", KeyPhase::Down),
                ),
                (
                    "the first Escape arrives before the second press",
                    Fail,
                    start()
                        .reading("けす")
                        .mark("", (0, 0))
                        .up("escape")
                        .wait(200)
                        .got_key("escape", KeyPhase::Down)
                        .wait(300)
                        .key_event("escape", KeyPhase::Down, Outcome::Swallowed),
                ),
                (
                    "yebisu dropped it",
                    Fail,
                    start().reading("けす").discard().up("escape"),
                ),
                (
                    "deleted with Backspace",
                    Pending,
                    start().reading("けす").mark("", (0, 0)).up("backspace"),
                ),
                (
                    "deleted with Backspace, and Escape afterwards",
                    Pending,
                    start()
                        .reading("けす")
                        .mark("", (0, 0))
                        .up("backspace")
                        .wait(500)
                        .presses("escape"),
                ),
                (
                    "Escape without a composition",
                    Pending,
                    start().presses("escape"),
                ),
                (
                    "still marked",
                    Pending,
                    start().reading("けす").up("escape"),
                ),
            ],
        ),
        table(
            json!({"check":"commits_arrive_once", "times":1}),
            vec![
                ("whole", Pass, converted().confirm(TEXT)),
                (
                    "in two pieces",
                    Pass,
                    converted()
                        .commit(TEXT, true, true)
                        .got_text("今日は")
                        .got_text("日本語を入力する"),
                ),
                (
                    "whole, then again in pieces",
                    Fail,
                    converted()
                        .confirm(TEXT)
                        .got_text("今日は")
                        .got_text("日本語を入力する")
                        .wait(200),
                ),
                (
                    "one piece twice",
                    Fail,
                    converted()
                        .commit(TEXT, true, true)
                        .got_text("今日は")
                        .got_text("今日は")
                        .got_text("日本語を入力する"),
                ),
                (
                    "a late duplicate",
                    Fail,
                    converted().confirm(TEXT).wait(700).got_text(TEXT).wait(200),
                ),
                (
                    "handed over twice, and both arrive",
                    Fail,
                    converted()
                        .confirm(TEXT)
                        .commit(TEXT, false, true)
                        .got_text(TEXT),
                ),
                (
                    "a character dropped",
                    Fail,
                    converted()
                        .commit(TEXT, true, true)
                        .got_text("今日は日本語入力する"),
                ),
                (
                    "the end dropped",
                    Fail,
                    converted()
                        .commit(TEXT, true, true)
                        .got_text("今日は日本語を")
                        .wait(2000),
                ),
                (
                    "lost",
                    Fail,
                    converted().commit(TEXT, true, true).wait(2000),
                ),
                (
                    "the reading came too",
                    Fail,
                    converted().got_text("きょうは").confirm(TEXT),
                ),
                (
                    "two parts, each once",
                    Pass,
                    converted()
                        .confirm(TEXT)
                        .mark("二回目", (0, 3))
                        .confirm("二回目"),
                ),
                (
                    "the first of two parts handed over again",
                    Fail,
                    converted()
                        .confirm(TEXT)
                        .mark("二回目", (0, 3))
                        .confirm("二回目")
                        .commit(TEXT, false, true)
                        .got_text(TEXT),
                ),
                ("on its way", Pending, converted().commit(TEXT, true, true)),
                (
                    "once more, before the app can say why",
                    Pending,
                    converted().confirm(TEXT).got_text("今日は").wait(20),
                ),
                ("not confirmed", Pending, converted()),
            ],
        ),
        table(
            json!({"check":"confirmed_as_marked", "field":"terminal"}),
            vec![
                ("what was marked", Pass, converted().confirm(TEXT)),
                (
                    "its reading instead",
                    Fail,
                    converted().confirm("きょうはにほんごをにゅうりょくする"),
                ),
                ("only the clause", Fail, converted().confirm("日本語を")),
                ("not confirmed", Pending, converted()),
            ],
        ),
        table(
            json!({"check":"clause_deleted", "field":"terminal", "emoji":true, "caret":true, "then_edited":true}),
            clause_deleted(),
        ),
    ]
}

/// かな|😀|変換: the emoji is 2..4 in UTF-16.
fn clause_deleted() -> Vec<(&'static str, crate::support::Want, Tape)> {
    let selected = || {
        tape()
            .wait(300)
            .reading("かなえがお")
            .mark("かな笑顔変換", (2, 4))
            .clause("かな😀変換", (2, 4))
    };
    let deleted = || selected().mark("かな変換", (2, 2)).up("backspace");
    vec![
        (
            "deleted, edited, confirmed",
            Pass,
            deleted().mark("かなも変換", (3, 3)).confirm("かなも変換"),
        ),
        (
            "the input method shows the reading first",
            Pass,
            selected()
                .mark("かなえがお変換", (5, 5))
                .mark("かなえが変換", (4, 4))
                .mark("かなえ変換", (3, 3))
                .mark("かな変換", (2, 2))
                .mark("かなも変換", (3, 3)),
        ),
        (
            "all of it went",
            Fail,
            selected().mark("", (0, 0)).up("backspace"),
        ),
        ("yebisu dropped it", Fail, selected().discard()),
        (
            "the rest was confirmed at once",
            Fail,
            selected()
                .commit("かな変換", true, true)
                .got_text("かな変換"),
        ),
        (
            "half an emoji stays",
            Fail,
            selected().mark("かな\u{fffd}変換", (3, 3)),
        ),
        (
            "the caret went to the end",
            Fail,
            selected().mark("かな変換", (4, 4)),
        ),
        ("lost after the delete", Fail, deleted().discard()),
        (
            "typing confirms the rest and starts the next one",
            Pass,
            deleted()
                .commit("かな変換", true, true)
                .got_text("かな変換")
                .mark("も", (1, 1))
                .confirm("も"),
        ),
        ("not edited yet", Pending, deleted()),
        (
            "confirmed with the emoji",
            Pending,
            selected().confirm("かな😀変換"),
        ),
        (
            "a clause without an emoji",
            Pending,
            tape()
                .mark("かな笑顔変換", (2, 4))
                .mark("かな変換", (2, 2))
                .mark("かなも変換", (3, 3)),
        ),
        (
            "a clause that is more than the emoji",
            Pending,
            tape()
                .mark("かな😀な変換", (2, 5))
                .mark("かな変換", (2, 2))
                .mark("かなも変換", (3, 3)),
        ),
        (
            "yebisu clears its state after the confirmation",
            Pass,
            deleted()
                .mark("かなも変換", (3, 3))
                .confirm("かなも変換")
                .discard(),
        ),
        (
            "the emoji at the end",
            Pending,
            tape()
                .mark("かな😀", (2, 4))
                .mark("かな", (2, 2))
                .mark("かなも", (3, 3)),
        ),
    ]
}
