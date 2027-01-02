//! The rounds of a cycle: for each one a right app, a hand that slips, and every way
//! in which yebisu can be wrong.
use crate::support::{Table, Tape, Want::*, rect, table_in, tape};
use serde_json::{Value, json};
use yebisu_check::event::{
    Button, Cells, Event, Found, KeyPhase, Outcome, Pointer, Received, TouchPhase,
};

fn option(tape: Tape, name: &str, value: &str) -> Tape {
    tape.screen(&format!("mode.options.{name}"), json!(value))
}

/// Left arrow and Command-G, each with Command as Local and as Control.
fn keys() -> Value {
    json!({"host":"h1", "vary":[{"option":"command_key","values":["local","ctrl"]}], "keys":[
        {"press":"left","gives":[{"input":"<left>"}]},
        {"press":"cmd-g","gives":[
            {"when":{"command_key":"local"},"input":"","runs":"none"},
            {"input":"<ctrl-g>"}]}]})
}

/// One round as it should go: asked for, pressed, and taken as done.
fn local(step: usize, press: &str, gives: impl Fn(Tape) -> Tape) -> impl Fn(Tape) -> Tape {
    let press = press.to_owned();
    move |tape| {
        gives(tape.round(step, &press, false).wait(90).down(&press))
            .up(&press)
            .round(step, &press, true)
    }
}

fn gives(key: &'static str) -> impl Fn(Tape) -> Tape {
    move |tape| match key {
        "" => tape,
        key => tape.got_key(key, KeyPhase::Down),
    }
}

/// All four rounds; `third` and `fourth` are those of Command-G.
fn whole(third: impl Fn(Tape) -> Tape, fourth: impl Fn(Tape) -> Tape) -> Tape {
    let start = option(tape(), "command_key", "local").begin();
    let tape = local(0, "left", gives("left"))(start);
    let tape = local(1, "left", gives("left"))(option(tape, "command_key", "ctrl"));
    let tape = third(option(tape, "command_key", "local"));
    fourth(option(tape, "command_key", "ctrl"))
}

fn presses() -> Vec<Table> {
    let quiet = || local(2, "cmd-g", gives(""));
    let chord = || local(3, "cmd-g", gives("ctrl-g"));
    let left = json!({"check":"key_cycle","press":"left"});
    let all = json!({"check":"key_cycle"});
    let as_local = json!({"check":"key_cycle","press":"cmd-g","in":{"command_key":"local"}});
    let as_ctrl = json!({"check":"key_cycle","press":"cmd-g","in":{"command_key":"ctrl"}});
    let ran = |tape: Tape| {
        tape.round(2, "cmd-g", false)
            .wait(90)
            .key_event(
                "cmd-g",
                KeyPhase::Down,
                Outcome::Command("find_next".into()),
            )
            .up("cmd-g")
            .round(2, "cmd-g", true)
    };
    // The hand is faster than the app: its second press comes before the next round.
    let doubled = |tape: Tape| {
        gives("ctrl-g")(tape.round(3, "cmd-g", false).wait(90).down("cmd-g")).up("cmd-g")
    };
    let twice_in_one = |tape: Tape| {
        ["", ""]
            .iter()
            .fold(tape.round(3, "cmd-g", false), |tape, _| {
                tape.wait(90)
                    .down("cmd-g")
                    .got_key("ctrl-g", KeyPhase::Down)
                    .up("cmd-g")
            })
    };
    let slipped = |tape: Tape| {
        // The round before asked for the arrow, and the hand gives one more.
        tape.round(3, "cmd-g", false)
            .presses("left")
            .wait(90)
            .down("cmd-g")
            .got_key("ctrl-g", KeyPhase::Down)
            .up("cmd-g")
            .round(3, "cmd-g", true)
    };
    vec![
        table_in(
            &keys(),
            all,
            vec![
                ("every round as it should be", Pass, whole(quiet(), chord())),
                (
                    "the last one was not asked for",
                    Pending,
                    whole(quiet(), |tape| tape),
                ),
                (
                    "the last one was not pressed",
                    Pending,
                    whole(quiet(), |tape| tape.round(3, "cmd-g", false).wait(9000)),
                ),
                (
                    "it leaks under Local",
                    Fail,
                    whole(local(2, "cmd-g", gives("ctrl-g")), chord()),
                ),
            ],
        ),
        table_in(
            &keys(),
            left,
            vec![
                (
                    "right, whatever the other key does",
                    Pass,
                    whole(local(2, "cmd-g", gives("ctrl-g")), |tape| tape),
                ),
                (
                    "not asked for",
                    Pending,
                    option(tape(), "command_key", "local"),
                ),
            ],
        ),
        table_in(
            &keys(),
            as_local,
            vec![
                ("nothing at all", Pass, whole(quiet(), |tape| tape)),
                (
                    "a chord leaks",
                    Fail,
                    whole(local(2, "cmd-g", gives("ctrl-g")), chord()),
                ),
                ("yebisu takes it for a command", Fail, whole(ran, chord())),
                (
                    "a chord leaks late, when the card is further on",
                    Fail,
                    whole(
                        |tape| quiet()(tape).got_key("ctrl-g", KeyPhase::Down),
                        chord(),
                    ),
                ),
                ("without a hand", Pending, {
                    let synthetic = |event: &Event| matches!(event, Event::Key { .. });
                    whole(quiet(), chord()).without(synthetic)
                }),
            ],
        ),
        table_in(
            &keys(),
            as_ctrl,
            vec![
                ("one chord", Pass, whole(quiet(), chord())),
                (
                    "a press gives nothing",
                    Fail,
                    whole(quiet(), local(3, "cmd-g", gives(""))).wait(2000),
                ),
                (
                    "a press gives two",
                    Fail,
                    whole(
                        quiet(),
                        local(3, "cmd-g", |tape| gives("ctrl-g")(gives("ctrl-g")(tape))),
                    ),
                ),
                (
                    "the second comes late",
                    Fail,
                    whole(quiet(), chord())
                        .wait(400)
                        .got_key("ctrl-g", KeyPhase::Down),
                ),
                (
                    "the mapping of the state before",
                    Fail,
                    whole(quiet(), local(3, "cmd-g", gives("cmd-g"))),
                ),
                (
                    "pressed twice: it is asked again",
                    Pending,
                    whole(quiet(), twice_in_one),
                ),
                (
                    "pressed twice, and once when it was asked again",
                    Pass,
                    chord()(whole(quiet(), twice_in_one).round(3, "cmd-g", true)),
                ),
                (
                    "the second of two gives nothing",
                    Fail,
                    whole(quiet(), |tape| {
                        tape.round(3, "cmd-g", false)
                            .down("cmd-g")
                            .got_key("ctrl-g", KeyPhase::Down)
                            .up("cmd-g")
                            .down("cmd-g")
                            .up("cmd-g")
                            .wait(2000)
                    }),
                ),
                (
                    "one more of the key before it",
                    Pass,
                    whole(quiet(), slipped),
                ),
                (
                    "the setting changes while it is down",
                    Pending,
                    whole(quiet(), |tape| {
                        let tape = tape.round(3, "cmd-g", false).down("cmd-g");
                        option(
                            tape.got_key("ctrl-g", KeyPhase::Down),
                            "command_key",
                            "local",
                        )
                        .up("cmd-g")
                    }),
                ),
                (
                    "pressed under the other setting",
                    Pending,
                    whole(quiet(), |tape| {
                        chord()(option(tape, "command_key", "local"))
                    }),
                ),
                (
                    "pressed again, and nothing came yet",
                    Pending,
                    whole(quiet(), doubled).down("cmd-g"),
                ),
                ("still held", Pending, {
                    whole(quiet(), |tape| {
                        tape.round(3, "cmd-g", false)
                            .down("cmd-g")
                            .got_key("ctrl-g", KeyPhase::Down)
                    })
                }),
            ],
        ),
    ]
}

/// The arrow is held with key reports off and on, and a letter that UIKit repeats.
fn holds() -> Vec<Table> {
    let cycle = json!({"host":"h1", "vary":[{"option":"key_reports","values":[false,true]}], "keys":[
        {"press":"right","repeats":5,"gives":[
            {"when":{"key_reports":true},"input":"<right>{repeats}<right:up>"},
            {"input":"<right>{repeats}"}]},
        {"press":"x","in":{"key_reports":false},"repeats":3,"gives":[{"input":"x{repeats}"}]}]});
    let held = |tape: Tape, sent: usize, came: usize, phase: KeyPhase| {
        let tape = tape
            .wait(90)
            .down("right")
            .got_key("right", KeyPhase::Down)
            .wait(500);
        let tape = (0..sent).fold(tape, |tape, repeat| {
            let tape = tape.repeat("right");
            if repeat < came {
                tape.got_key("right", phase)
            } else {
                tape
            }
        });
        tape.up("right")
    };
    let reports =
        |tape: Tape, on: bool| tape.host(if on { "report_keys" } else { "report_keys off" });
    let off = |tape: Tape| reports(tape, false).round(0, "right", false);
    let on = |tape: Tape| reports(tape, true).round(1, "right", false);
    let down = KeyPhase::Down;
    let first = || held(off(tape()), 8, 8, down).round(0, "right", true);
    let released = |tape: Tape| tape.got_key("right", KeyPhase::Up);
    let arrow = json!({"check":"key_cycle","press":"right"});
    let letter = json!({"check":"key_cycle","press":"x"});
    let letters = |typed: usize, came: usize| {
        let tape = reports(tape(), false).round(2, "x", false).wait(90);
        let tape = tape.key_event("x", down, Outcome::InputMethod);
        let tape = (0..typed).fold(tape, |tape, one| {
            let tape = tape.wait(90).commit("x", false, true);
            if one < came { tape.got_text("x") } else { tape }
        });
        tape.up("x")
    };
    vec![
        table_in(
            &cycle,
            arrow,
            vec![
                (
                    "both ways",
                    Pass,
                    released(held(on(first()), 8, 8, KeyPhase::Repeat)),
                ),
                ("the next press comes right behind the release", Pass, {
                    // The host notes the release a moment before the hand is down again.
                    let tape = released(held(on(first()), 8, 8, KeyPhase::Repeat));
                    tape.round(1, "right", true).down("right")
                }),
                ("only without reports", Pending, first()),
                (
                    "a repeat is lost",
                    Fail,
                    released(held(on(first()), 8, 7, KeyPhase::Repeat)).wait(2000),
                ),
                (
                    "a repeat comes twice",
                    Fail,
                    released(
                        held(on(first()), 8, 8, KeyPhase::Repeat)
                            .got_key("right", KeyPhase::Repeat),
                    ),
                ),
                (
                    "no release, although the program asked for it",
                    Fail,
                    held(on(first()), 8, 8, KeyPhase::Repeat).wait(2000),
                ),
                (
                    "a release that nobody asked for",
                    Fail,
                    released(held(off(tape()), 8, 8, down)),
                ),
                (
                    "it goes on after the release",
                    Fail,
                    held(off(tape()), 8, 8, down)
                        .wait(600)
                        .got_key("right", down),
                ),
                (
                    "let go too early: it is asked again",
                    Pending,
                    released(held(on(first()), 2, 2, KeyPhase::Repeat)),
                ),
            ],
        ),
        table_in(
            &cycle,
            letter,
            vec![
                ("UIKit repeats the letter", Pass, letters(5, 5)),
                ("one is lost", Fail, letters(5, 4).wait(2000)),
                ("let go too early", Pending, letters(2, 2)),
                (
                    "nothing was pressed",
                    Pending,
                    letters(0, 0).without(|event| matches!(event, Event::Key { .. })),
                ),
            ],
        ),
    ]
}

/// Copy and Paste: what lands on the pasteboard, and who reads it.
fn clipboard() -> Vec<Table> {
    let cycle = json!({"host":"h1","rest_ms":200,
        "vary":[{"option":"terminal_priority","values":[false,true]}],
        "keys":[
        {"press":"cmd-c","gives":[
            {"when":{"terminal_priority":false},"copies":{"block":"abcdefghijklmnopqrstuvwxy","lines":"lines"}},
            {"input":"<ctrl-c>"}]},
        {"press":"cmd-v","gives":[
            {"when":{"terminal_priority":false},"input":"<paste:clip-a>","reads":true},
            {"input":"<ctrl-v>","reads":false}]}]});
    let app = || {
        tape()
            .screen("mode.options.terminal_priority", json!(false))
            .prints("abcdefghijklmnopqrstuvwxy", 4, 0)
            .begin()
    };
    let terminal = || {
        app()
            .screen("mode.options.terminal_priority", json!(true))
            .wait(20)
    };
    let press = |tape: Tape, step: usize, key: &str, then: &dyn Fn(Tape) -> Tape| {
        then(tape.round(step, key, false).down(key))
            .up(key)
            .wait(300)
    };
    let word = "abcdefghijklmnopqrst\nuvwxy";
    let read = |tape: Tape| {
        tape.add(Event::PasteboardRead {
            by: "paste".into(),
            got: Some(Found {
                kind: "text".into(),
                size: 6,
                own: true,
            }),
        })
    };
    let copy = |within: bool| json!({"check":"key_cycle","press":"cmd-c","in":{"terminal_priority":within}});
    let paste = |within: bool| json!({"check":"key_cycle","press":"cmd-v","in":{"terminal_priority":within}});
    let pasted = |tape: Tape| tape.got(Received::Paste("clip-a".into()));
    vec![
        table_in(
            &cycle,
            copy(false),
            vec![
                (
                    "once, as the pane wraps it",
                    Pass,
                    press(app(), 0, "cmd-c", &|t| t.clipboard(2, word)),
                ),
                (
                    "in one line",
                    Fail,
                    press(app(), 0, "cmd-c", &|t| {
                        t.clipboard(2, "abcdefghijklmnopqrstuvwxy")
                    }),
                ),
                (
                    "twice",
                    Fail,
                    press(app(), 0, "cmd-c", &|t| {
                        t.clipboard(2, word).clipboard(3, word)
                    }),
                ),
                ("nothing", Fail, press(app(), 0, "cmd-c", &|t| t).wait(2000)),
                (
                    "once more when the card has gone on",
                    Fail,
                    press(app(), 0, "cmd-c", &|t| t.clipboard(2, word))
                        .round(0, "cmd-c", true)
                        .clipboard(3, word),
                ),
                (
                    "a key beside it",
                    Fail,
                    press(app(), 0, "cmd-c", &|t| {
                        t.clipboard(2, word).got_key("ctrl-c", KeyPhase::Down)
                    }),
                ),
                ("nothing yet", Pending, press(app(), 0, "cmd-c", &|t| t)),
                (
                    "no press",
                    Pending,
                    app().round(0, "cmd-c", false).clipboard(2, word),
                ),
            ],
        ),
        table_in(
            &cycle,
            copy(true),
            vec![
                (
                    "the chord alone",
                    Pass,
                    press(terminal(), 1, "cmd-c", &|t| {
                        t.got_key("ctrl-c", KeyPhase::Down)
                    }),
                ),
                (
                    "a copy beside it",
                    Fail,
                    press(terminal(), 1, "cmd-c", &|t| {
                        t.got_key("ctrl-c", KeyPhase::Down).clipboard(2, word)
                    }),
                ),
                (
                    "a copy that iPadOS makes by itself",
                    Fail,
                    press(terminal(), 1, "cmd-c", &|t| {
                        t.got_key("ctrl-c", KeyPhase::Down).puts(2, false)
                    }),
                ),
                (
                    "what the session puts there for the next round",
                    Pass,
                    press(terminal(), 1, "cmd-c", &|t| {
                        t.got_key("ctrl-c", KeyPhase::Down)
                    })
                    .round(1, "cmd-c", true)
                    .puts(2, true),
                ),
                ("not asked for", Pending, terminal()),
            ],
        ),
        table_in(
            &cycle,
            paste(false),
            vec![
                (
                    "read and pasted",
                    Pass,
                    press(app(), 2, "cmd-v", &|t| pasted(read(t))),
                ),
                (
                    "pasted without a read",
                    Fail,
                    press(app(), 2, "cmd-v", &pasted).wait(2000),
                ),
                (
                    "another text",
                    Fail,
                    press(app(), 2, "cmd-v", &|t| {
                        read(t).got(Received::Paste("clip-b".into()))
                    }),
                ),
                (
                    "no press",
                    Pending,
                    pasted(read(app().round(2, "cmd-v", false))),
                ),
            ],
        ),
        table_in(
            &cycle,
            paste(true),
            vec![
                (
                    "a key, and nobody reads",
                    Pass,
                    press(terminal(), 3, "cmd-v", &|t| {
                        t.got_key("ctrl-v", KeyPhase::Down)
                    }),
                ),
                (
                    "the pasteboard is read",
                    Fail,
                    press(terminal(), 3, "cmd-v", &|t| {
                        read(t).got_key("ctrl-v", KeyPhase::Down)
                    }),
                ),
                ("not asked for", Pending, terminal()),
            ],
        ),
    ]
}

/// A finger from the right half of 日 to C, and then over 日本, each with Copy.
fn targets() -> Vec<Table> {
    const BLOCK: &str = "日本語 ABC";
    let copied = json!({"is":"menu","name":"edit_bar","picked":"Copy"});
    let cycle = json!({"host":"h1","targets":[
        {"name":"all","by":"finger","block":BLOCK,"from":{"column":1},"to":{"column":9},"ends":copied},
        {"name":"two","by":"finger","block":BLOCK,"from":{"column":0},"to":{"column":3},
            "ends":copied,"rest_ms":300}]});
    let begin = || {
        tape()
            .window(1376.0, 1032.0, 42)
            .prints(BLOCK, 4, 10)
            .begin()
            .wait(300)
    };
    let drag = |tape: Tape, by: Pointer, from: u16, to: u16| {
        tape.on_cell(by, TouchPhase::Began, 4, from)
            .on_cell(by, TouchPhase::Moved, 4, to)
    };
    let lift = |tape: Tape, by: Pointer, to: u16| tape.on_cell(by, TouchPhase::Ended, 4, to);
    let shows = |tape: Tape, text: &str, first: u16, last: u16| {
        tape.add(Event::Selection {
            text: Some(text.into()),
            range: true,
        })
        .add(Event::Drawn {
            part: "highlight".into(),
            field: None,
            text: None,
            on: None,
            rect: Some(rect(280.0, 130.0, 80.0, 20.0)),
            whole: true,
            covered: false,
            cells: vec![Cells(4, first, last)],
        })
    };
    let copy = |tape: Tape, text: &str| {
        tape.wait(400)
            .add(Event::Menu {
                name: "edit_bar".into(),
                items: vec!["Copy".into(), "Paste".into()],
                id: Some(1),
                picked: Some("Copy".into()),
                ended: None,
            })
            .clipboard(2, text)
            .wait(300)
    };
    let finger = Pointer::Finger;
    let first = |tape: Tape, text: &str, cells: (u16, u16)| {
        let tape = drag(tape.round(0, "all", false), finger, 11, 19);
        copy(lift(shows(tape, text, cells.0, cells.1), finger, 19), text)
    };
    let good = || first(begin(), BLOCK, (10, 19)).round(0, "all", true);
    let missed = |tape: Tape| {
        let tape = drag(tape.round(0, "all", false), finger, 12, 19);
        copy(
            lift(shows(tape, "本語 ABC", 12, 19), finger, 19),
            "本語 ABC",
        )
        .round(0, "all", true)
    };
    let check = |name: &str| {
        json!({"check":"in_round","round":name,"checks":[
            {"check":"selects","pointer":"finger","block":BLOCK,"clipboard":"lines"}]})
    };
    let second = |tape: Tape, text: &str, last: u16| {
        let tape = drag(tape.round(1, "two", false), finger, 10, 13);
        copy(lift(shows(tape, text, 10, last), finger, 13), text)
    };
    vec![
        table_in(
            &cycle,
            check("all"),
            vec![
                ("whole characters", Pass, good()),
                (
                    "half of one is missing",
                    Fail,
                    first(begin(), "本語 ABC", (12, 19)).wait(300),
                ),
                ("another text is copied", Fail, {
                    let tape = drag(begin().round(0, "all", false), finger, 11, 19);
                    copy(lift(shows(tape, BLOCK, 10, 19), finger, 19), "日本語 AB").wait(300)
                }),
                (
                    "the hand missed the mark: it is asked again",
                    Pending,
                    missed(begin()),
                ),
                (
                    "missed, and right the second time",
                    Pass,
                    first(missed(begin()), BLOCK, (10, 19)),
                ),
                (
                    "missed, and wrong the second time",
                    Fail,
                    first(missed(begin()), "本語 ABC", (12, 19)).wait(300),
                ),
                ("with the trackpad", Pending, {
                    let pad = Pointer::Trackpad;
                    let tape = drag(begin().round(0, "all", false), pad, 11, 19);
                    copy(lift(shows(tape, BLOCK, 10, 19), pad, 19), BLOCK)
                }),
                ("without Copy", Pending, {
                    let tape = drag(begin().round(0, "all", false), finger, 11, 19);
                    lift(shows(tape, BLOCK, 10, 19), finger, 19).wait(3000)
                }),
                (
                    "the second one is wrong, which is not its concern",
                    Pass,
                    second(good(), "日", 11),
                ),
            ],
        ),
        table_in(
            &cycle,
            check("two"),
            vec![
                ("the second of two", Pass, second(good(), "日本", 13)),
                (
                    "it ends in the middle of a character",
                    Fail,
                    second(good(), "日", 11).wait(300),
                ),
                ("only the first", Pending, good()),
            ],
        ),
        // The secondary button ends a round and is no drag.
        table_in(
            &json!({"host":"h1","targets":[{"name":"all","by":"trackpad","block":BLOCK,
                "from":{"column":0},"to":{"column":9,"near":1},
                "ends":{"is":"touched","pointer":"trackpad","button":"secondary","phase":"ended"}}]}),
            json!({"check":"in_round","round":"all","checks":[
                {"check":"never","what":{"is":"copied"},"given":{"is":"touched","phase":"began"}}]}),
            {
                let click = |tape: Tape| {
                    [TouchPhase::Began, TouchPhase::Ended].into_iter().fold(
                        tape.wait(300),
                        |tape, phase| {
                            tape.add(Event::Touch {
                                phase,
                                pointer: Pointer::Trackpad,
                                x: 900.0,
                                y: 500.0,
                                cell: None,
                                button: Some(Button::Secondary),
                                on: None,
                            })
                        },
                    )
                };
                let pad = Pointer::Trackpad;
                let dragged = || lift(drag(begin().round(0, "all", false), pad, 10, 18), pad, 18);
                vec![
                    ("nothing is copied", Pass, click(dragged()).wait(300)),
                    (
                        "the lift copies",
                        Fail,
                        click(dragged().clipboard(2, BLOCK)).wait(300),
                    ),
                    ("no click", Pending, dragged()),
                    (
                        "only the click",
                        Pending,
                        click(begin().round(0, "all", false)),
                    ),
                ]
            },
        ),
    ]
}

/// The controls of a sheet by name: the finger, and the control drawn as chosen.
fn words() -> Vec<Table> {
    let on = |part: &str| json!({"is":"drawn","part":part,"on":true});
    let finger = |part: &str| json!({"is":"touched","pointer":"finger","on":part,"phase":"ended"});
    let cycle = json!({"host":"h1","asks":[
        {"name":"compact","say":"Compact","hand":finger("setting:compact"),"done":on("setting:compact")},
        {"name":"large","say":"Larger","hand":finger("setting:large"),"done":on("setting:large"),"rest_ms":200}]});
    let control = |tape: Tape, part: &str, x: f32, on: bool| {
        tape.add(Event::Drawn {
            part: part.into(),
            field: None,
            text: None,
            on: Some(on),
            rect: Some(rect(x, 100.0, 90.0, 44.0)),
            whole: true,
            covered: false,
            cells: Vec::new(),
        })
    };
    let begin = || {
        let tape = control(tape(), "setting:compact", 100.0, false);
        control(tape, "setting:large", 300.0, false).begin()
    };
    let taps = |tape: Tape, x: f32| {
        tape.wait(300)
            .touch(Pointer::Finger, TouchPhase::Began, x, 120.0)
            .touch(Pointer::Finger, TouchPhase::Ended, x, 120.0)
    };
    let first = |tape: Tape| {
        control(
            taps(tape.round(0, "compact", false), 120.0),
            "setting:compact",
            100.0,
            true,
        )
        .wait(300)
    };
    let check = |name: &str, key: &str| {
        json!({"check":"in_round","round":name,"checks":[
            {"check":"is","fact":{"screen":"mode.options.compact"},"value":key == "compact",
                "given":{"is":"touched","phase":"ended"}},
            {"check":"receives_nothing","given":{"is":"touched","phase":"ended"}}]})
    };
    let compact = |tape: Tape, on: bool| tape.screen("mode.options.compact", json!(on));
    vec![
        table_in(
            &cycle,
            check("compact", "compact"),
            vec![
                ("chosen and in force", Pass, compact(first(begin()), true)),
                (
                    "drawn as chosen and not in force",
                    Pending,
                    compact(first(begin()), false),
                ),
                (
                    "and the next round begins",
                    Fail,
                    compact(first(begin()), false)
                        .round(0, "compact", true)
                        .round(1, "large", false),
                ),
                (
                    "the finger goes on to the terminal",
                    Fail,
                    compact(first(begin()), true).got_text("x"),
                ),
                (
                    "nobody touched it",
                    Pending,
                    compact(begin().round(0, "compact", false), true),
                ),
                (
                    "another control",
                    Pending,
                    compact(taps(begin().round(0, "compact", false), 320.0), true),
                ),
            ],
        ),
        table_in(
            &cycle,
            check("large", "large"),
            vec![
                (
                    "after its rest",
                    Pass,
                    control(
                        taps(
                            compact(first(begin()), false)
                                .round(0, "compact", true)
                                .round(1, "large", false),
                            320.0,
                        ),
                        "setting:large",
                        300.0,
                        true,
                    )
                    .wait(300),
                ),
                ("not asked for", Pending, compact(first(begin()), false)),
            ],
        ),
    ]
}

pub fn tables() -> Vec<Table> {
    [presses(), holds(), clipboard(), targets(), words()]
        .into_iter()
        .flatten()
        .collect()
}
