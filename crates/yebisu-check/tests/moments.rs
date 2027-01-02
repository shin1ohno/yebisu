//! The patterns of what is painted, logged, opened, read and touched: each with
//! the wrong behaviour it has to show, and with what must not count for it.
mod support;

use serde_json::{Value, json};
use support::{Table, Tape, Want::*, painted, rect, table, tape};
use yebisu_check::event::{
    At, Button, By, Event, Field, Found, KeyPhase, LinkState, Opening, Origin, Outcome, Over,
    Phase, Placement, Pointer, Received,
    TouchPhase::{Began, Cancelled, Ended, Hover, Moved},
    Via,
};

fn start() -> Tape {
    tape().wait(300)
}

fn once(what: Value) -> Value {
    json!({"check":"seen","what":what,"times":{"exactly":1}})
}

fn never(what: Value, given: Value) -> Value {
    json!({"check":"never","what":what,"given":given})
}

fn follows(first: Value, then: Value) -> Value {
    json!({"check":"follows","first":first,"then":then,"ms":1500})
}

fn frame(tape: Tape, host: &str, generation: u64, kept: bool, marks: &[&str]) -> Tape {
    tape.wait(30).add(Event::Frame {
        host: host.into(),
        generation,
        columns: 80,
        rows: 40,
        kept,
        marks: marks.iter().map(|mark| (*mark).to_owned()).collect(),
    })
}

fn opened(tape: Tape, to: Opening, address: Option<&str>, accepted: bool) -> Tape {
    tape.add(Event::Opened {
        to,
        address: address.map(str::to_owned),
        accepted: Some(accepted),
    })
}

fn log(tape: Tape, code: &str) -> Tape {
    let at_ms = tape.ms();
    tape.add(Event::Log {
        code: code.into(),
        time: "2026-12-31T10:00:00.000Z".into(),
        at_ms,
    })
}

fn away(tape: Tape, phase: Phase, utc: Option<u64>) -> Tape {
    tape.add(Event::Lifecycle { phase, utc })
}

/// A trip whose sleep the record's clock did not count.
fn trip(seconds: u64, utc: bool) -> Tape {
    let at = |ms: u64| utc.then_some(1_800_000_000_000 + ms);
    away(
        away(start(), Phase::Background, at(0)).wait(2000),
        Phase::Active,
        at(seconds * 1000),
    )
}

fn screen() -> Vec<Table> {
    let cancel = json!({"is":"touched","pointer":"finger","phase":"ended","on":"link_card.cancel"});
    let card = || {
        start()
            .window(1032.0, 1376.0, 60)
            .part("link_card", "", rect(300.0, 300.0, 400.0, 200.0))
            .part("link_card.open", "開く", rect(320.0, 420.0, 100.0, 44.0))
            .part(
                "link_card.cancel",
                "キャンセル",
                rect(560.0, 420.0, 100.0, 44.0),
            )
    };
    let tap = |tape: Tape, x: f32, y: f32| {
        tape.wait(300)
            .touch(Pointer::Finger, Began, x, y)
            .wait(60)
            .touch(Pointer::Finger, Ended, x, y)
    };
    let connected = json!({"is":"link","state":"connected","host":"h1"});
    vec![
        table(
            follows(cancel, json!({"is":"drawn","part":"link_card","gone":true})),
            vec![
                (
                    "the card goes",
                    Pass,
                    tap(card(), 600.0, 440.0)
                        .wait(16)
                        .gone("link_card")
                        .gone("link_card.open")
                        .gone("link_card.cancel"),
                ),
                ("the card stays", Fail, tap(card(), 600.0, 440.0).wait(2000)),
                (
                    "another button was touched",
                    Pending,
                    tap(card(), 330.0, 440.0).wait(2000),
                ),
                (
                    "the card was under a sheet, so nobody touched it",
                    Pending,
                    tap(
                        card().add(
                            match painted(
                                "link_card.cancel",
                                None,
                                Some(rect(560.0, 420.0, 100.0, 44.0)),
                            ) {
                                Event::Drawn { part, rect, .. } => Event::Drawn {
                                    part,
                                    rect,
                                    covered: true,
                                    field: None,
                                    text: None,
                                    on: None,
                                    whole: true,
                                    cells: Vec::new(),
                                },
                                other => other,
                            },
                        ),
                        600.0,
                        440.0,
                    )
                    .wait(2000),
                ),
            ],
        ),
        table(
            never(
                json!({"is":"drawn","part":"status_line","contains":"paused"}),
                json!({"is":"any_key","origin":"hardware"}),
            ),
            vec![
                (
                    "typing works and the line says nothing",
                    Pass,
                    start()
                        .types("a")
                        .part("status_line", "h1", rect(0.0, 0.0, 9.0, 9.0)),
                ),
                (
                    "it says paused",
                    Fail,
                    start().types("a").part(
                        "status_line",
                        "input paused",
                        rect(0.0, 0.0, 9.0, 9.0),
                    ),
                ),
                ("nobody typed", Pending, start().wait(900)),
            ],
        ),
        // A connection is no picture: something new has to be painted.
        table(
            follows(
                connected,
                json!({"is":"frame","host":"h1","kept":false,"current":true}),
            ),
            vec![
                (
                    "the new screen",
                    Pass,
                    frame(
                        start().link(LinkState::Connected, 2),
                        "h1",
                        2,
                        false,
                        &["M3"],
                    ),
                ),
                (
                    "connected, and nothing new was painted",
                    Fail,
                    start().link(LinkState::Connected, 2).wait(3000),
                ),
                (
                    "the retained frame under the veil",
                    Fail,
                    frame(
                        start().link(LinkState::Connected, 2),
                        "h1",
                        2,
                        true,
                        &["M3"],
                    )
                    .wait(3000),
                ),
                (
                    "a surface of the old connection",
                    Fail,
                    frame(
                        start().link(LinkState::Connected, 2),
                        "h1",
                        1,
                        false,
                        &["M3"],
                    )
                    .wait(3000),
                ),
                (
                    "the screen of another host",
                    Fail,
                    frame(
                        start().link(LinkState::Connected, 2),
                        "h2",
                        2,
                        false,
                        &["M3"],
                    )
                    .wait(3000),
                ),
                ("no connection", Pending, start().wait(3000)),
            ],
        ),
        table(
            once(json!({"is":"frame","mark":"tab-3"})),
            vec![
                (
                    "the marker of the tab is readable",
                    Pass,
                    frame(start(), "h1", 1, false, &["tab-3", "p1"]),
                ),
                (
                    "the screen shows the other tab",
                    Pending,
                    frame(start(), "h1", 1, false, &["tab-2"]),
                ),
                (
                    "twice, with another one between",
                    Fail,
                    frame(
                        frame(start(), "h1", 1, false, &["tab-3"]),
                        "h1",
                        1,
                        false,
                        &["tab-3", "p2"],
                    ),
                ),
            ],
        ),
        table(
            once(json!({"is":"drawn","part":"row:*","on":true})),
            vec![
                (
                    "one row is selected",
                    Pass,
                    row(row(start(), "row:a", true), "row:b", false),
                ),
                (
                    "two are",
                    Fail,
                    row(row(start(), "row:a", true), "row:b", true),
                ),
                (
                    "it is scrolled out of its list",
                    Pending,
                    start().add(
                        match painted("row:a", None, Some(rect(0.0, 90.0, 90.0, 0.0))) {
                            Event::Drawn { part, rect, .. } => Event::Drawn {
                                part,
                                rect,
                                on: Some(true),
                                field: None,
                                text: None,
                                whole: false,
                                covered: false,
                                cells: Vec::new(),
                            },
                            other => other,
                        },
                    ),
                ),
                ("no row, but a tab", Pending, row(start(), "tab:a", true)),
            ],
        ),
    ]
}

fn row(tape: Tape, part: &str, on: bool) -> Tape {
    tape.add(Event::Drawn {
        part: part.into(),
        field: None,
        text: None,
        on: Some(on),
        rect: Some(rect(0.0, 0.0, 90.0, 20.0)),
        whole: true,
        covered: false,
        cells: Vec::new(),
    })
}

fn system() -> Vec<Table> {
    let to_browser = json!({"is":"opened","to":"browser"});
    let address = "https://pages.invalid/a";
    let read = |tape: Tape, own: bool| {
        tape.add(Event::PasteboardRead {
            by: "terminal".into(),
            got: Some(Found {
                kind: "public.text".into(),
                size: 4,
                own,
            }),
        })
    };
    let chord = |tape: Tape| tape.down("ctrl-v").up("ctrl-v");
    let picture = |tape: Tape, parts: &[&str]| {
        tape.add(Event::Picture {
            by: By::System,
            file: None,
            parts: parts.iter().map(|part| (*part).to_owned()).collect(),
        })
    };
    vec![
        table(
            once(json!({"is":"opened","to":"browser","address":address,"accepted":true})),
            vec![
                (
                    "the address of the card, once",
                    Pass,
                    opened(start(), Opening::Browser, Some(address), true),
                ),
                (
                    "twice on a double tap",
                    Fail,
                    opened(
                        opened(start(), Opening::Browser, Some(address), true),
                        Opening::Browser,
                        Some(address),
                        true,
                    ),
                ),
                (
                    "another address than the card named",
                    Pending,
                    opened(start(), Opening::Browser, Some("https://x.invalid"), true),
                ),
                (
                    "the system did not take it",
                    Pending,
                    opened(start(), Opening::Browser, Some(address), false),
                ),
                (
                    "a notification",
                    Pending,
                    opened(start(), Opening::Notification, None, true),
                ),
            ],
        ),
        table(
            never(to_browser, json!({"is":"touched","phase":"ended"})),
            vec![
                ("a short tap opens nothing", Pass, start().tap().wait(900)),
                (
                    "it does",
                    Fail,
                    opened(start().tap(), Opening::Browser, Some(address), true),
                ),
                ("no tap", Pending, start().wait(900)),
            ],
        ),
        table(
            never(
                json!({"is":"pasteboard_read"}),
                json!({"is":"key","chord":"ctrl-v","origin":"hardware"}),
            ),
            vec![
                ("the chord goes to the terminal", Pass, chord(start())),
                (
                    "yebisu reads the pasteboard for it",
                    Fail,
                    read(chord(start()), true),
                ),
                ("no chord", Pending, read(start(), true)),
            ],
        ),
        table(
            once(json!({"is":"pasteboard_read","by":"terminal","own":true})),
            vec![
                ("what the session had put there", Pass, read(start(), true)),
                ("what another app copied", Pending, read(start(), false)),
                (
                    "there was nothing",
                    Pending,
                    start().add(Event::PasteboardRead {
                        by: "terminal".into(),
                        got: None,
                    }),
                ),
                ("twice", Fail, read(read(start(), true), true)),
            ],
        ),
        table(
            once(json!({"is":"log","code":"grace_expired"})),
            vec![
                ("once", Pass, log(start(), "grace_expired")),
                (
                    "twice",
                    Fail,
                    log(log(start(), "grace_expired").wait(900), "grace_expired"),
                ),
                ("another code", Pending, log(start(), "connecting")),
            ],
        ),
        table(
            once(
                json!({"is":"after","first":{"is":"log","code":"disconnected"},
                "then":{"is":"log","code":"connecting"}}),
            ),
            vec![
                (
                    "in this order",
                    Pass,
                    log(log(start(), "disconnected"), "connecting"),
                ),
                (
                    "the other way round",
                    Pending,
                    log(log(start(), "connecting"), "disconnected"),
                ),
                (
                    "it tried twice",
                    Fail,
                    log(
                        log(log(start(), "disconnected"), "connecting"),
                        "connecting",
                    ),
                ),
            ],
        ),
        table(
            never(
                json!({"is":"log","code":"connecting"}),
                json!({"is":"lifecycle","phase":"background"}),
            ),
            vec![
                ("the link was kept", Pass, log(trip(5, true), "foreground")),
                ("it was not", Fail, log(trip(5, true), "connecting")),
                ("no trip", Pending, log(start(), "connecting")),
            ],
        ),
        table(
            once(json!({"is":"picture","by":"system","part":"edit_bar"})),
            vec![
                (
                    "with the bar on it",
                    Pass,
                    picture(start(), &["edit_bar", "highlight"]),
                ),
                ("without the bar", Pending, picture(start(), &["highlight"])),
                (
                    "two of them",
                    Fail,
                    picture(picture(start(), &["edit_bar"]), &["edit_bar"]),
                ),
            ],
        ),
    ]
}

fn times() -> Vec<Table> {
    let finger = |phase: &str| json!({"is":"touched","pointer":"finger","phase":phase});
    let held = json!({"is":"lasted","from":finger("began"),"to":finger("ended"),"at_least":500});
    let lifecycle = |phase: &str| json!({"is":"lifecycle","phase":phase});
    let within = json!({"is":"lasted","from":lifecycle("background"),"to":lifecycle("active"),
        "at_most":20_000});
    let beyond = json!({"is":"lasted","from":lifecycle("background"),"to":lifecycle("active"),
        "at_least":20_000});
    let any = json!({"is":"any_of","of":[{"is":"any_key","origin":"hardware"}, finger("began")]});
    let idle = json!({"is":"lasted","from":any,"to":{"is":"any_key","origin":"hardware"},
        "at_least":60_000});
    let hold = |ms: u64| {
        start()
            .touch(Pointer::Finger, Began, 9.0, 9.0)
            .wait(ms)
            .touch(Pointer::Finger, Ended, 9.0, 9.0)
    };
    vec![
        table(
            once(held),
            vec![
                ("a hold", Pass, hold(700)),
                ("a tap is none", Pending, hold(60)),
                ("not lifted yet", Pending, {
                    start().touch(Pointer::Finger, Began, 9.0, 9.0).wait(5000)
                }),
                (
                    "two holds",
                    Fail,
                    hold(700)
                        .touch(Pointer::Finger, Began, 9.0, 9.0)
                        .wait(700)
                        .touch(Pointer::Finger, Ended, 9.0, 9.0),
                ),
            ],
        ),
        table(
            once(within),
            vec![
                ("ten seconds away", Pass, trip(10, true)),
                // Two seconds by the record, twenty-five by the clock on the wall.
                ("a longer trip", Pending, trip(25, true)),
                (
                    "a record without the wall clock cannot say so",
                    Pending,
                    trip(10, false),
                ),
                ("two of them", Fail, {
                    let second = away(trip(10, true), Phase::Background, Some(1_800_000_020_000));
                    away(second, Phase::Active, Some(1_800_000_021_000))
                }),
            ],
        ),
        table(
            once(beyond),
            vec![
                ("twenty-five seconds away", Pass, trip(25, true)),
                ("ten", Pending, trip(10, true)),
                (
                    "the clock was set back meanwhile",
                    Pass,
                    away(
                        away(start(), Phase::Background, Some(1_800_000_000_000)).wait(21_000),
                        Phase::Active,
                        Some(1_700_000_000_000),
                    ),
                ),
                ("twice", Fail, {
                    let second = away(trip(25, true), Phase::Background, Some(1_800_000_050_000));
                    away(second, Phase::Active, Some(1_800_000_090_000))
                }),
            ],
        ),
        table(
            once(idle),
            vec![
                (
                    "a minute without a hand",
                    Pass,
                    start().types("a").wait(61_000).types("b"),
                ),
                (
                    "a key in the middle of it",
                    Pending,
                    start()
                        .types("a")
                        .wait(40_000)
                        .types("x")
                        .wait(40_000)
                        .types("b"),
                ),
                (
                    "a touch in the middle of it",
                    Pending,
                    start()
                        .types("a")
                        .wait(40_000)
                        .tap()
                        .wait(40_000)
                        .types("b"),
                ),
                (
                    "two such minutes",
                    Fail,
                    start()
                        .types("a")
                        .wait(61_000)
                        .types("b")
                        .wait(61_000)
                        .types("c"),
                ),
            ],
        ),
    ]
}

fn touches() -> Vec<Table> {
    let touch = |pointer, phase, button, on| Event::Touch {
        phase,
        pointer,
        x: 500.0,
        y: 300.0,
        cell: None,
        button,
        on,
    };
    let panes = || {
        start().window(1032.0, 1376.0, 60).screen(
            "layout.panes",
            json!([
                {"id":"p1","rect":{"x":200.0,"y":50.0,"w":400.0,"h":600.0}},
                {"id":"p2","rect":{"x":600.0,"y":50.0,"w":400.0,"h":600.0}}
            ]),
        )
    };
    let drag = json!({"is":"touched","on":"pane:p1","ended_on":"pane:p2"});
    let slide = |from: f32, to: f32| {
        panes()
            .touch(Pointer::Finger, Began, from, 300.0)
            .wait(90)
            .touch(Pointer::Finger, Moved, (from + to) / 2.0, 300.0)
            .wait(90)
            .touch(Pointer::Finger, Ended, to, 300.0)
    };
    vec![
        table(
            once(json!({"is":"touched","phase":"began"})),
            vec![
                (
                    "any pointer",
                    Pass,
                    start().add(touch(Pointer::Pencil, Began, None, None)),
                ),
                // An answer is given on the card: it is no tap on the app.
                (
                    "a tap on the card",
                    Pending,
                    start().add(touch(Pointer::Finger, Began, None, Some(Over::Card))),
                ),
                (
                    "a pointer that only hovers",
                    Pending,
                    start().add(touch(Pointer::Trackpad, Hover, None, None)),
                ),
                ("twice", Fail, {
                    start()
                        .add(touch(Pointer::Finger, Began, None, None))
                        .add(touch(Pointer::Finger, Began, None, None))
                }),
            ],
        ),
        table(
            once(json!({"is":"touched","on":"card","phase":"began"})),
            vec![
                (
                    "when it is asked for",
                    Pass,
                    start().add(touch(Pointer::Finger, Began, None, Some(Over::Card))),
                ),
                ("on the terminal", Pending, start().tap()),
                ("twice", Fail, {
                    start()
                        .add(touch(Pointer::Finger, Began, None, Some(Over::Card)))
                        .add(touch(Pointer::Finger, Began, None, Some(Over::Card)))
                }),
            ],
        ),
        table(
            once(json!({"is":"touched","pointer":"trackpad","phase":"began","button":"secondary"})),
            vec![
                (
                    "the second button",
                    Pass,
                    start().add(touch(
                        Pointer::Trackpad,
                        Began,
                        Some(Button::Secondary),
                        None,
                    )),
                ),
                (
                    "the first one",
                    Pending,
                    start().add(touch(Pointer::Trackpad, Began, Some(Button::Primary), None)),
                ),
                (
                    "a record that does not say which",
                    Pending,
                    start().add(touch(Pointer::Trackpad, Began, None, None)),
                ),
                ("twice", Fail, {
                    let click = touch(Pointer::Trackpad, Began, Some(Button::Secondary), None);
                    start().add(click.clone()).add(click)
                }),
            ],
        ),
        table(
            once(drag),
            vec![
                ("from pane to pane", Pass, slide(300.0, 700.0)),
                ("inside one", Pending, slide(300.0, 500.0)),
                ("the other way", Pending, slide(700.0, 300.0)),
                (
                    "iPadOS took the finger away",
                    Pending,
                    panes().touch(Pointer::Finger, Began, 300.0, 300.0).touch(
                        Pointer::Finger,
                        Cancelled,
                        700.0,
                        300.0,
                    ),
                ),
                ("twice", Fail, {
                    slide(300.0, 700.0)
                        .touch(Pointer::Finger, Began, 300.0, 300.0)
                        .touch(Pointer::Finger, Ended, 700.0, 300.0)
                }),
            ],
        ),
        table(
            once(json!({"is":"touched","phase":"began","on":"terminal"})),
            vec![
                (
                    "its own picture is the terminal",
                    Pass,
                    panes()
                        .part("composition", "今", rect(480.0, 290.0, 90.0, 20.0))
                        .touch(Pointer::Finger, Began, 500.0, 300.0),
                ),
                (
                    "so is a match of Find",
                    Pass,
                    panes()
                        .part("find.matches", "", rect(480.0, 290.0, 90.0, 20.0))
                        .touch(Pointer::Finger, Began, 500.0, 300.0),
                ),
                (
                    "a bar over the terminal",
                    Pending,
                    panes()
                        .part("edit_bar", "", rect(480.0, 290.0, 90.0, 20.0))
                        .touch(Pointer::Finger, Began, 500.0, 300.0),
                ),
                (
                    "beside it",
                    Pending,
                    panes().touch(Pointer::Finger, Began, 20.0, 300.0),
                ),
                ("twice", Fail, panes().tap().tap()),
            ],
        ),
    ]
}

fn marked_at(at: Option<usize>) -> Tape {
    start().add(Event::Mark {
        field: Field::Find,
        text: "に".into(),
        selected: None,
        accepted: true,
        at,
        client: None,
        retired: false,
    })
}

/// The new arguments of patterns that were there before.
fn details() -> Vec<Table> {
    let split = |tape: Tape, direction: &str| {
        tape.request("pane.split", json!({"direction": direction, "lines": 3}))
    };
    let received = |bytes: &str, link: u64| {
        start().add(Event::Received {
            at: At {
                host: "h1".into(),
                pane: "p1".into(),
            },
            what: Received::Key {
                chord: "ctrl-enter".into(),
                phase: KeyPhase::Down,
            },
            bytes: Some(bytes.into()),
            link: Some(link),
        })
    };
    let closed = |picked: Option<&str>, ended: &str| {
        start().add(Event::Menu {
            name: "edit".into(),
            items: Vec::new(),
            id: Some(2),
            picked: picked.map(str::to_owned),
            ended: Some(ended.into()),
        })
    };
    let mark = |accepted: bool, retired: bool| {
        start().add(Event::Mark {
            field: Field::Terminal,
            text: "に".into(),
            selected: None,
            accepted,
            at: None,
            client: None,
            retired,
        })
    };
    let commit = |accepted: bool, retired: bool, via: Option<Via>| {
        start().add(Event::Commit {
            field: Field::Terminal,
            text: "に".into(),
            composing: !retired,
            accepted,
            via,
            client: None,
            retired,
        })
    };
    let keyboard = |language: Option<&str>| {
        start().add(Event::Keyboard {
            placement: Placement::Docked,
            frame: rect(0.0, 900.0, 1032.0, 476.0),
            hardware: false,
            language: language.map(str::to_owned),
        })
    };
    let key = |usage: Option<u16>| {
        start().add(Event::Key {
            phase: KeyPhase::Down,
            chord: "¥".into(),
            origin: Origin::Hardware,
            outcome: Outcome::InputMethod,
            usage,
            characters: Some("¥".into()),
        })
    };
    let twice = |tape: Tape| {
        let last = tape.events.last().map(|event| event.event.clone());
        tape.add(last.unwrap_or(Event::NothingHappened))
    };
    let of = |what: Value, good: Tape, others: Vec<(&'static str, Tape)>| {
        let mut cases = vec![("it", Pass, good.clone()), ("twice", Fail, twice(good))];
        cases.extend(others.into_iter().map(|(name, tape)| (name, Pending, tape)));
        table(once(what), cases)
    };
    vec![
        of(
            json!({"is":"request","method":"pane.split","args":{"direction":"right"}}),
            split(start(), "right"),
            vec![
                ("down instead of right", split(start(), "down")),
                (
                    "a host that names no arguments",
                    start().request("pane.split", json!({})),
                ),
            ],
        ),
        of(
            json!({"is":"received","at":"h1/p1","bytes":"1B5B31333B3575"}),
            received("1b5b31333b3575", 1),
            vec![
                ("another encoding of the same key", received("0a", 1)),
                (
                    "a host that keeps no bytes",
                    start().got_key("ctrl-enter", KeyPhase::Down),
                ),
            ],
        ),
        of(
            json!({"is":"received","link":2}),
            received("0a", 2),
            vec![("over the first connection", received("0a", 1))],
        ),
        of(
            json!({"is":"received","text":"ab"}),
            start().got_text("ab"),
            vec![("in two pieces", start().got_text("a").got_text("b"))],
        ),
        of(
            json!({"is":"menu","name":"edit","picked":"paste"}),
            closed(Some("paste"), "picked"),
            vec![
                ("another entry", closed(Some("copy"), "picked")),
                ("nothing was picked", closed(None, "touch_outside")),
            ],
        ),
        of(
            json!({"is":"menu","name":"edit","ended":"touch_outside"}),
            closed(None, "touch_outside"),
            vec![("it was picked from", closed(Some("copy"), "picked"))],
        ),
        of(
            json!({"is":"marked","refused_too":true}),
            mark(false, false),
            vec![("nothing was marked", start())],
        ),
        of(
            json!({"is":"marked","refused_too":true,"retired":true}),
            mark(false, true),
            vec![("the client is the one of now", mark(false, false))],
        ),
        of(
            json!({"is":"marked","field":"find","at":4}),
            marked_at(Some(4)),
            vec![
                ("at the beginning of the field", marked_at(Some(0))),
                ("nobody knows", marked_at(None)),
            ],
        ),
        of(
            json!({"is":"committed","refused_too":true,"retired":true}),
            commit(false, true, None),
            vec![("the client is the one of now", commit(true, false, None))],
        ),
        of(
            json!({"is":"committed","via":"unmark"}),
            commit(true, false, Some(Via::Unmark)),
            vec![
                ("another call", commit(true, false, Some(Via::Insert))),
                ("a record that names none", commit(true, false, None)),
            ],
        ),
        of(
            json!({"is":"keyboard","language":"ja-JP"}),
            keyboard(Some("ja-JP")),
            vec![
                ("English", keyboard(Some("en-US"))),
                ("nobody knows", keyboard(None)),
            ],
        ),
        of(
            json!({"is":"key","chord":"¥","usage":137,"characters":"¥"}),
            key(Some(137)),
            vec![
                ("another key with the same name", key(Some(49))),
                ("nobody knows", key(None)),
            ],
        ),
        of(
            json!({"is":"copied","own":false}),
            start().add(Event::Clipboard {
                change: 4,
                text: None,
                types: vec!["public.png".into()],
                own: Some(false),
                put: None,
            }),
            vec![(
                "yebisu wrote it",
                start().add(Event::Clipboard {
                    change: 4,
                    text: None,
                    types: Vec::new(),
                    own: Some(true),
                    put: None,
                }),
            )],
        ),
        of(
            json!({"is":"focus","field":"terminal","takes_text":true,"responder":"text"}),
            start().add(Event::Focus {
                field: Field::Terminal,
                takes_text: true,
                responder: Some("text".into()),
                client: Some(3),
            }),
            vec![(
                "the keys go to another view",
                start().add(Event::Focus {
                    field: Field::Terminal,
                    takes_text: true,
                    responder: Some("keys".into()),
                    client: Some(3),
                }),
            )],
        ),
        of(
            json!({"is":"scrolled","by":"host","host":"h1"}),
            start().add(Event::Scrolled {
                at: At {
                    host: "h1".into(),
                    pane: "p1".into(),
                },
                by: By::Host,
                lines: Some(1.0),
                top: None,
            }),
            vec![("nothing scrolled", start())],
        ),
    ]
}

#[test]
fn a_moment_shows_what_is_wrong_and_nothing_else() {
    let tables = [screen(), system(), times(), touches(), details()];
    let wrong: Vec<String> = tables.iter().flatten().flat_map(Table::run).collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
