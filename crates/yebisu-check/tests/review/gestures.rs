//! The conditions of each gesture, its trips and its hosts.
use super::story::{Story, Want, story, table};
use serde_json::{Value, json};
use yebisu_check::{
    event::{Event, Kind, PaneSize},
    result::Status,
};

const ITEMS: &[&str] = &["x/1.1"];

fn plain() -> Story {
    story(ITEMS)
}
fn done(story: Story) -> Story {
    story.ends(Status::Pass)
}
fn key(chord: &str) -> Value {
    json!({"k": "key", "phase": "down", "chord": chord, "origin": "hardware", "outcome": "terminal"})
}
fn received(text: &str) -> Value {
    json!({"k": "received", "at": {"host": "h1", "pane": "p1"}, "what": {"text": text}})
}
fn mark(text: &str) -> Value {
    json!({"k": "mark", "field": "terminal", "text": text, "selected": null, "accepted": true})
}
fn phase(phase: &str, utc: u64) -> Value {
    json!({"k": "lifecycle", "phase": phase, "utc": utc})
}
fn log(code: &str, ms: u64) -> Value {
    json!({"k": "log", "code": code, "time": "1.5", "at_ms": ms})
}

#[test]
fn the_kind_is_the_one_the_host_named() {
    let typed = || plain().with(&[key("a"), received("a")]);
    table(
        "kind:x/1.",
        vec![
            ("right", Want::Good, "one: Herdr 1", done(typed())),
            (
                "no terminal",
                Want::Good,
                "no terminal",
                done(plain().header(|h| h.host = "none".into())),
            ),
            (
                "no kind",
                Want::Bad,
                "did not say",
                done(typed().header(|h| h.kind = None)),
            ),
            (
                "another kind",
                Want::Bad,
                "says it is Herdr 2",
                done(typed().header(|h| h.kind = Some(Kind::Herdr2))),
            ),
            (
                "the owner's host",
                Want::Bad,
                "not one of a practice",
                done(typed().header(|h| h.host = "saved".into())),
            ),
            (
                "input at a host that never greeted",
                Want::Bad,
                "h2 took part",
                done(typed().change(
                    |event| matches!(event, Event::Received { .. }),
                    json!({"at": {"host": "h2", "pane": "p1"}}),
                )),
            ),
            (
                "no header",
                Want::Bad,
                "no header",
                done(typed().without(|event| matches!(event, Event::Header(_)))),
            ),
        ],
    );
    table(
        "protocol:x/1.",
        vec![
            (
                "right",
                Want::Good,
                "Herdr 1 0.9.0, protocol 3",
                done(typed()),
            ),
            (
                "no version",
                Want::Bad,
                "no version",
                done(typed().header(|h| h.version = None)),
            ),
            (
                "no protocol",
                Want::Bad,
                "no version",
                done(typed().header(|h| h.generation = None)),
            ),
        ],
    );
}

#[test]
fn the_prefix_is_the_one_the_host_was_started_with() {
    let own = |prefix: &str| {
        let mut story = plain().header(|h| h.prefix = Some(prefix.into()));
        story.catalog["gestures"][0]["prepare"][0]["prefix"] = json!("ctrl-a");
        story
    };
    table(
        "prefix:x/1.",
        vec![
            ("Herdr's default", Want::Good, "ctrl-b", done(plain())),
            ("the host's own", Want::Good, "ctrl-a", done(own("ctrl-a"))),
            (
                "the default in place of it",
                Want::Bad,
                "not ctrl-a",
                done(own("ctrl-b")),
            ),
            (
                "unknown",
                Want::Bad,
                "unknown",
                done(plain().header(|h| h.prefix = None)),
            ),
            (
                "a host nobody opened",
                Want::Bad,
                "none that",
                done(plain().header(|h| h.host = "h2".into())),
            ),
        ],
    );
}

#[test]
fn a_build_names_whole_commits() {
    for (name, cut) in [("commit:x/1.", true), ("sdk:x/1.", false)] {
        let with = |text: &str| {
            done(plain().header(|h| {
                let field = if cut { &mut h.commit } else { &mut h.sdk };
                *field = text.into();
            }))
        };
        table(
            name,
            vec![
                ("right", Want::Good, super::story::SHA, done(plain())),
                ("missing", Want::Bad, "is", with("")),
                ("short", Want::Bad, "0123456", with("0123456")),
                (
                    "dirty",
                    Want::Bad,
                    "-dirty",
                    with(&format!("{}-dirty", super::story::SHA)),
                ),
            ],
        );
    }
}

#[test]
fn composed_before_is_what_the_record_says() {
    let earlier = |mut story: Story| {
        // After the launch and before the gesture.
        story.events.insert(1, super::story::event(mark("にほん")));
        story
    };
    table(
        "composed:x/1.",
        vec![
            (
                "initial",
                Want::Good,
                "initial",
                done(plain().with(&[mark("に")])),
            ),
            (
                "before",
                Want::Good,
                "composed before",
                done(earlier(plain()).header(|h| h.composed = true)),
            ),
            (
                "before, and it says initial",
                Want::Bad,
                "has a composition",
                done(earlier(plain())),
            ),
            (
                "before the session",
                Want::Good,
                "before the record began",
                done(plain().header(|h| h.composed = true)),
            ),
            ("another process", Want::Good, "initial", {
                let mut story = earlier(plain());
                story
                    .events
                    .insert(2, super::story::event(json!({"k": "launch", "pid": 8})));
                done(story)
            }),
            (
                "no launch",
                Want::Open,
                "no launch",
                done(plain().without(|e| matches!(e, Event::Launch { .. }))),
            ),
        ],
    );
}

#[test]
fn the_keyboard_is_the_one_whose_keys_came() {
    let typed = || plain().with(&[key("a")]);
    table("keyboard:x/1.", vec![
        ("attached", Want::Good, "hardware keyboard, ja-JP", done(typed())),
        ("software", Want::Good, "software keyboard", done(plain().header(|h| h.hardware = Some(false)))),
        ("a key from nowhere", Want::Bad, "no keyboard was attached", done(typed().header(|h| h.hardware = Some(false)))),
        ("attached in the middle", Want::Good, "software", done(plain().header(|h| h.hardware = Some(false)).with(&[
            json!({"k": "keyboard", "placement": "hidden", "frame": {"x": 0, "y": 0, "w": 0, "h": 0}, "hardware": true}),
            key("a")]))),
        ("unknown", Want::Bad, "nobody knows", done(typed().header(|h| h.hardware = None))),
        ("no language", Want::Open, "no input language", done(typed().header(|h| h.language = None))),
    ]);
    table(
        "language:x/1.",
        vec![
            (
                "nothing composed",
                Want::Good,
                "en-US",
                done(typed().header(|h| h.language = Some("en-US".into()))),
            ),
            (
                "kana",
                Want::Good,
                "composed from kana",
                done(plain().with(&[mark("に")])),
            ),
            (
                "Latin letters",
                Want::Good,
                "composed from Latin",
                done(plain().with(&[mark("n")])),
            ),
            (
                "composed in English",
                Want::Bad,
                "composed with en-US",
                done(
                    plain()
                        .header(|h| h.language = Some("en-US".into()))
                        .with(&[mark("に")]),
                ),
            ),
            (
                "no language",
                Want::Open,
                "no input language",
                done(plain().header(|h| h.language = Some(String::new()))),
            ),
        ],
    );
}

#[test]
fn the_highlight_goes_as_the_setting_says() {
    let drawn = |there: bool| {
        let mut part = json!({"k": "drawn", "part": "highlight"});
        if there {
            part["rect"] = json!({"x": 1, "y": 1, "w": 9, "h": 9});
        }
        part
    };
    let typed = |after: &[Value]| plain().with(&[drawn(true), key("a")]).with(after);
    let keep = |story: Story| story.header(|h| h.highlight = Some("keep".into()));
    table(
        "highlight:x/1.",
        vec![
            (
                "nothing was selected",
                Want::Good,
                "clear",
                done(plain().with(&[key("a")])),
            ),
            (
                "cleared",
                Want::Good,
                "as the first key showed",
                done(typed(&[drawn(false)])),
            ),
            ("it stays", Want::Bad, "cleared it: false", done(typed(&[]))),
            (
                "it goes much later",
                Want::Bad,
                "cleared it: false",
                done(typed(&[]).after(5000, drawn(false))),
            ),
            ("kept", Want::Good, "keep", done(keep(typed(&[])))),
            (
                "gone although it is kept",
                Want::Bad,
                "cleared it: true",
                done(keep(typed(&[drawn(false)]))),
            ),
            (
                "missing",
                Want::Bad,
                "missing",
                done(plain().header(|h| h.highlight = None)),
            ),
            (
                "nonsense",
                Want::Bad,
                "maybe",
                done(plain().header(|h| h.highlight = Some("maybe".into()))),
            ),
        ],
    );
}

#[test]
fn both_sides_agree_on_report_all() {
    let set = |host, app| {
        done(plain().header(move |h| {
            h.host_report_all = host;
            h.report_all = app;
        }))
    };
    table(
        "report_all:x/1.",
        vec![
            ("off", Want::Good, "off", set(Some(false), Some(false))),
            ("on", Want::Good, "on", set(Some(true), Some(true))),
            (
                "the app never heard of it",
                Want::Bad,
                "host has true",
                set(Some(true), Some(false)),
            ),
            (
                "the host does not say",
                Want::Bad,
                "does not say",
                set(None, Some(false)),
            ),
        ],
    );
}

#[test]
fn a_gesture_starts_on_an_empty_pane() {
    table(
        "empty_start:x/1.",
        vec![
            (
                "empty",
                Want::Good,
                "1 rows",
                done(plain().with(&[key("a"), received("a")])),
            ),
            (
                "text from before",
                Want::Bad,
                "9 rows",
                done(plain().header(|h| h.filled = Some(9))),
            ),
            (
                "a receipt before the hand",
                Want::Bad,
                "before the first input",
                done(plain().with(&[received("a"), key("a")])),
            ),
            (
                "nobody looked",
                Want::Bad,
                "nobody looked",
                done(plain().header(|h| h.filled = None)),
            ),
        ],
    );
}

#[test]
fn a_record_is_whole_to_its_last_word() {
    let word = || plain().with(&[key("a"), received("after-"), received("156")]);
    table(
        "whole_to:x/1.",
        vec![
            ("whole", Want::Good, "events to the end", done(word())),
            (
                "the word is missing",
                Want::Open,
                "did not arrive",
                done(plain().with(&[received("after-15")])),
            ),
            (
                "events were lost",
                Want::Bad,
                "lost",
                done(word().with(&[json!({"k": "lost", "count": 2})])),
            ),
        ],
    );
}

#[test]
fn receipts_lie_inside_the_results_events() {
    let word = || done(plain().with(&[key("a"), received("a")]));
    let moved = |range: fn((u64, u64)) -> (u64, u64)| {
        let mut story = word();
        let claim = &mut story.kept().claims[0];
        claim.events = range(claim.events);
        story
    };
    table(
        "receipts:x/1.",
        vec![
            ("inside", Want::Good, "1 receipts", word()),
            (
                "one behind the end",
                Want::Bad,
                "is outside",
                moved(|(from, to)| (from, to - 1)),
            ),
            (
                "another beginning",
                Want::Bad,
                "begins at",
                moved(|(from, to)| (from + 1, to)),
            ),
        ],
    );
}

#[test]
fn a_hold_has_its_kind_and_the_size_of_the_pane() {
    let touch =
        |phase: &str| json!({"k": "touch", "phase": phase, "pointer": "finger", "x": 9, "y": 9});
    let menu = json!({"k": "menu", "name": "edit", "items": ["Paste"]});
    let held = |ms: u64| plain().with(&[touch("began")]).after(ms, touch("ended"));
    let layout = |panes: &[(&str, u32, u32, u32, u32)]| {
        let panes: Vec<Value> = panes
            .iter()
            .map(|(id, x, y, w, h)| json!({"id": id, "rect": {"x": x, "y": y, "w": w, "h": h}}))
            .collect();
        json!({"k": "screen", "key": "layout.panes", "value": panes})
    };
    let one = |ms: u64| {
        let held = plain().with(&[layout(&[("p1", 0, 0, 800, 480)]), touch("began")]);
        held.after(ms, touch("ended"))
    };
    // The focus, and so the header, is on a pane of the whole size.
    let beside = || {
        let at = [("p1", 400, 0, 400, 480), ("p2", 0, 0, 400, 240)];
        let held = plain().with(&[layout(&at), touch("began")]);
        held.after(700, touch("ended"))
    };
    table(
        "hold_kind:x/1.",
        vec![
            (
                "no menu",
                Want::Good,
                "Herdr 1, 1 holds, 1 without",
                done(held(700)),
            ),
            (
                "a menu",
                Want::Good,
                "1 holds, 0 without",
                done(held(700).with(&[menu])),
            ),
            ("a tap", Want::Open, "no finger was held", done(held(100))),
            (
                "no kind",
                Want::Bad,
                "did not say",
                done(held(700).header(|h| h.kind = None)),
            ),
        ],
    );
    table(
        "hold_size:x/1.",
        vec![
            (
                "a size",
                Want::Good,
                "p1: 80 x 24 cells, 800 x 480 pt, without a menu",
                done(one(700)),
            ),
            (
                "the pane under the finger, not the one with the focus",
                Want::Good,
                "40 x 12 cells, 400 x 240 pt, without a menu",
                done(beside()),
            ),
            (
                "another layout since",
                Want::Good,
                "p2: 40 x 12 cells",
                done(beside().with(&[layout(&[("p2", 0, 0, 800, 480)])])),
            ),
            (
                "no pane",
                Want::Bad,
                "missing",
                done(one(700).header(|h| h.pane = None)),
            ),
            (
                "no size",
                Want::Bad,
                "no size",
                done(one(700).header(|h| h.pane = Some(PaneSize::default()))),
            ),
            ("a tap", Want::Open, "no finger was held", done(one(100))),
            (
                "a pane that nobody saw",
                Want::Open,
                "which pane was under",
                done(held(700)),
            ),
        ],
    );
}

#[test]
fn the_settings_are_those_the_gesture_asked_for() {
    let set = |value: bool| {
        let mut story = plain();
        story.catalog["gestures"][0]["prepare"] =
            json!([{"do": "set", "option": "terminal_priority", "value": value}]);
        done(story)
    };
    table(
        "settings:x/1.",
        vec![
            (
                "as prepared",
                Want::Good,
                "terminal_priority false",
                set(false),
            ),
            ("another value", Want::Bad, "was not true", set(true)),
            (
                "one is missing",
                Want::Bad,
                "shortcut_style is missing",
                done(plain().header(|h| {
                    h.options.remove("shortcut_style");
                })),
            ),
        ],
    );
}

#[test]
fn three_settings_outlive_the_process() {
    let values = |priority: bool| {
        [
            json!({"k": "screen", "key": "mode.options.compact", "value": true}),
            json!({"k": "screen", "key": "mode.options.terminal_priority", "value": priority}),
            json!({"k": "screen", "key": "mode.options.board_hidden", "value": true}),
        ]
    };
    let launch = json!({"k": "launch", "pid": 8});
    let again = |after: &[Value]| {
        done(
            plain()
                .with(&values(true))
                .with(std::slice::from_ref(&launch))
                .with(after),
        )
    };
    table(
        "restored:x/1.",
        vec![
            (
                "the same",
                Want::Good,
                "compact true, terminal_priority true",
                again(&values(true)),
            ),
            (
                "one fell back",
                Want::Bad,
                "terminal_priority was true and is false",
                again(&values(false)),
            ),
            (
                "not read again",
                Want::Bad,
                "not read on both sides",
                again(&values(true)[..2]),
            ),
            (
                "no relaunch",
                Want::Open,
                "not started again",
                done(plain().with(&values(true))),
            ),
        ],
    );
}

#[test]
fn the_session_began_on_the_day_of_its_part() {
    let dated = |date: &str| {
        let mut story = done(plain());
        story.kept().started = date.into();
        story
    };
    table(
        "started:x/1.",
        vec![
            (
                "the same day",
                Want::Good,
                super::story::DATE,
                done(plain()),
            ),
            (
                "the day before",
                Want::Open,
                "began on 2027-01-01",
                dated("2027-01-01T23:59:00+09:00"),
            ),
            ("no date", Want::Bad, "no date", dated("")),
            (
                "no zone",
                Want::Bad,
                "no date",
                dated("2027-01-02T09:30:00"),
            ),
            (
                "the gesture has none",
                Want::Bad,
                "has no date",
                done(plain().header(|h| h.date = String::new())),
            ),
        ],
    );
}

/// Left for the background at noon and back 9 s later.
fn away(phases: &[(&str, u64)]) -> Story {
    let mut story = plain();
    for (number, (named, at)) in phases.iter().enumerate() {
        story = story.after(1000, phase(named, 1_798_848_000_000 + at));
        story = story.with(&[log(named, 100 + number as u64)]);
    }
    story
}
const BACKGROUND: &[(&str, u64)] = &[
    ("inactive", 0),
    ("background", 400),
    ("foreground", 8000),
    ("active", 9000),
];

#[test]
fn a_trip_says_how_far_away_the_app_was() {
    let inactive = [("inactive", 0), ("active", 6000)];
    table(
        "trip_kind:x/1.",
        vec![
            (
                "background",
                Want::Good,
                "one: background",
                done(away(BACKGROUND)),
            ),
            (
                "inactive only",
                Want::Good,
                "inactive only",
                done(away(&inactive)),
            ),
            (
                "two of them",
                Want::Good,
                "trip 2: background",
                done({
                    let mut first = away(&inactive);
                    first = first.with(&[
                        phase("inactive", 1_798_849_000_000),
                        phase("background", 1_798_849_000_100),
                        phase("active", 1_798_849_001_000),
                    ]);
                    first
                }),
            ),
            ("nobody left", Want::Open, "never left", done(plain())),
            (
                "no inactive phase",
                Want::Open,
                "did not say",
                done(away(&[("foreground", 0), ("active", 10)])),
            ),
        ],
    );
    table(
        "trip_phases:x/1.",
        vec![
            (
                "in order",
                Want::Good,
                "inactive 00:00:00.000Z, background 00:00:00.400Z",
                done(away(BACKGROUND)),
            ),
            (
                "no times",
                Want::Bad,
                "no time",
                done(away(BACKGROUND).change(
                    |event| matches!(event, Event::Lifecycle { .. }),
                    json!({"utc": null}),
                )),
            ),
            (
                "backwards",
                Want::Bad,
                "went back",
                done(away(&[
                    ("inactive", 500),
                    ("background", 0),
                    ("active", 900),
                ])),
            ),
        ],
    );
}

#[test]
fn a_trip_has_its_times_its_policy_and_its_connections() {
    table(
        "trip_times:x/1.",
        vec![
            (
                "sent",
                Want::Good,
                "back 00:00:09.000Z, sent 00:00:10.0",
                done(away(BACKGROUND).after(1000, key("enter"))),
            ),
            (
                "nothing sent",
                Want::Open,
                "no Return was sent after it",
                done(away(BACKGROUND)),
            ),
            (
                "sent before the last trip only",
                Want::Open,
                "trip 2: no Return",
                done(
                    away(BACKGROUND)
                        .after(1000, key("enter"))
                        .with(&[phase("inactive", 1_798_849_000_000)])
                        .with(&[phase("active", 1_798_849_001_000)]),
                ),
            ),
            (
                "sent after the last one",
                Want::Good,
                "nothing sent before the next; one, trip 2",
                done(
                    away(BACKGROUND)
                        .with(&[phase("inactive", 1_798_849_000_000)])
                        .with(&[phase("active", 1_798_849_001_000)])
                        .after(1000, key("enter")),
                ),
            ),
            (
                "a Return in yebisu's own field",
                Want::Open,
                "no Return was sent",
                done(away(BACKGROUND).after(
                    1000,
                    json!({"k": "key", "phase": "down", "chord": "enter",
                        "origin": "hardware", "outcome": "field"}),
                )),
            ),
            (
                "no time",
                Want::Bad,
                "no time",
                done(away(BACKGROUND).change(
                    |event| matches!(event, Event::Lifecycle { .. }),
                    json!({"utc": null}),
                )),
            ),
        ],
    );
    table(
        "trip_policy:x/1.",
        vec![
        ("read", Want::Good, "Return: automatic", done(away(BACKGROUND))),
        ("not read", Want::Bad, "was not read", done(away(BACKGROUND).without(
            |event| matches!(event, Event::Screen { key, .. } if key.contains("return_policy"))))),
    ],
    );
    let link = |state: &str, generation: u64| json!({"k": "link", "host": "h1", "state": state, "generation": generation});
    table(
        "trip_links:x/1.",
        vec![
            ("kept", Want::Good, "h1 4 -> 4", done(away(BACKGROUND))),
            (
                "dialed again",
                Want::Good,
                "h1 4 -> 5",
                done(away(BACKGROUND).with(&[link("connecting", 5), link("connected", 5)])),
            ),
            (
                "gone",
                Want::Good,
                "not connected",
                done(away(BACKGROUND).with(&[link("disconnected", 4)])),
            ),
            (
                "no host",
                Want::Bad,
                "no host was connected",
                done(away(BACKGROUND).without(|e| matches!(e, Event::Link { .. }))),
            ),
        ],
    );
}

#[test]
fn a_trip_has_the_lines_of_the_log() {
    let of = |code: &'static str| move |event: &Event| matches!(event, Event::Log { code: named, .. } if named == code);
    table(
        "trip_log:x/1.",
        vec![
            (
                "all lines",
                Want::Good,
                "background 101",
                done(away(BACKGROUND)),
            ),
            (
                "no background line",
                Want::Bad,
                "no background line",
                done(away(BACKGROUND).without(of("background"))),
            ),
            (
                "no active line",
                Want::Bad,
                "no active line",
                done(away(BACKGROUND).without(of("active"))),
            ),
            (
                "the time goes back",
                Want::Bad,
                "go back",
                done(away(BACKGROUND).change(of("active"), json!({"at_ms": 3}))),
            ),
        ],
    );
}

#[test]
fn only_practice_hosts_were_dialed() {
    let dialed = |count: u64| json!({"k": "screen", "key": "dialed.other", "value": count});
    let other = || plain().with(&[dialed(2)]);
    let before = |mut story: Story| {
        story.events.insert(1, super::story::event(dialed(5)));
        story.without(|event| matches!(event, Event::Screen { key, value } if key == "dialed.other" && value == 0))
    };
    for (name, want) in [
        ("only_practice:x/1.", Want::Bad),
        ("only_prepared:x/1.", Want::Open),
    ] {
        table(name, vec![
            ("none", Want::Good, "no address but", done(plain())),
            ("before this part", Want::Good, "no address but", done(before(plain()))),
            ("another host", want, "2 dials", done(other())),
            ("the process before had dialed more", want, "2 dials", {
                let mut story = other();
                story.events.insert(0, super::story::event(dialed(5)));
                done(story)
            }),
            ("another one after a relaunch too", want, "3 dials", done(other().with(&[
                json!({"k": "launch", "pid": 8}), dialed(0), dialed(1)]))),
            ("another host on the screen", Want::Bad, "was on the screen", done(plain().with(&[
                json!({"k": "frame", "host": "saved", "generation": 1, "columns": 1, "rows": 1})]))),
            ("nothing was counted", Want::Open, "no dial was counted", done(plain().without(
                |event| matches!(event, Event::Screen { key, .. } if key.starts_with("dialed"))))),
            ("no practice host", Want::Open, "no practice host", done(plain().change(
                |event| matches!(event, Event::Screen { key, .. } if key == "dialed.practice"), json!({"value": 0})))),
        ]);
    }
}
