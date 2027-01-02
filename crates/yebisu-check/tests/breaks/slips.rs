//! A right app under a hand that slips in a cycle, and what such a slip must not hide.
use crate::support::{Table, Tape, Want::*, table_in, tape};
use serde_json::json;
use yebisu_check::event::{Event, Found, KeyPhase};

/// Copy, and a chord that copies nothing and leaves the pasteboard alone.
fn copies() -> Vec<Table> {
    let cycle = json!({"host":"h1","rest_ms":200,"keys":[
        {"press":"cmd-c","gives":[{"copies":"abc","reads":false}]},
        {"press":"ctrl-c","gives":[{"input":"<ctrl-c>","reads":false}]}]});
    let copy = |tape: Tape, change: i64| {
        tape.wait(90)
            .down("cmd-c")
            .clipboard(change, "abc")
            .up("cmd-c")
    };
    let chord = |tape: Tape| {
        tape.wait(90)
            .down("ctrl-c")
            .got_key("ctrl-c", KeyPhase::Down)
            .up("ctrl-c")
    };
    let read = |tape: Tape| {
        tape.add(Event::PasteboardRead {
            by: "paste".into(),
            got: Some(Found {
                kind: "text".into(),
                size: 3,
                own: true,
            }),
        })
    };
    let first = |tape: Tape| copy(tape.round(0, "cmd-c", false), 2).wait(250);
    vec![
        table_in(
            &cycle,
            json!({"check":"key_cycle","press":"cmd-c"}),
            vec![
                ("once", Pass, first(tape())),
                (
                    "pressed twice, and each copied: it is asked again",
                    Pending,
                    copy(copy(tape().round(0, "cmd-c", false), 2), 3).wait(250),
                ),
                (
                    "pressed twice, and then once as it was asked",
                    Pass,
                    first(
                        copy(copy(tape().round(0, "cmd-c", false), 2), 3)
                            .wait(250)
                            .round(0, "cmd-c", true),
                    ),
                ),
                (
                    "pressed twice, and the second copied nothing",
                    Fail,
                    copy(tape().round(0, "cmd-c", false), 2)
                        .wait(90)
                        .down("cmd-c")
                        .up("cmd-c")
                        .wait(2000),
                ),
                (
                    "pressed twice, and the second copied two times",
                    Fail,
                    copy(copy(tape().round(0, "cmd-c", false), 2), 3)
                        .clipboard(4, "abc")
                        .wait(250),
                ),
            ],
        ),
        table_in(
            &cycle,
            json!({"check":"key_cycle","press":"ctrl-c"}),
            vec![
                (
                    "alone",
                    Pass,
                    chord(tape().round(1, "ctrl-c", false)).wait(250),
                ),
                (
                    "with a Copy behind it, which copies",
                    Pass,
                    copy(chord(tape().round(1, "ctrl-c", false)), 2).wait(250),
                ),
                (
                    "with a Paste behind it, which reads",
                    Pass,
                    read(
                        chord(tape().round(1, "ctrl-c", false))
                            .wait(90)
                            .down("cmd-v"),
                    )
                    .up("cmd-v")
                    .wait(250),
                ),
                (
                    "it copies by itself",
                    Fail,
                    chord(tape().round(1, "ctrl-c", false))
                        .clipboard(2, "abc")
                        .wait(250),
                ),
            ],
        ),
    ]
}

pub fn tables() -> Vec<Table> {
    copies()
}
