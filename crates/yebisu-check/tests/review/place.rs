//! What stands on the screen while the asking gesture runs.
use super::story::{Story, Want, event, story, table};
use serde_json::{Value, json};
use yebisu_check::{
    event::Event,
    result::{Environment, Status},
};

/// The gesture that asks runs, after another one on `h1`.
fn running(events: &[Value]) -> Story {
    story(&["x/1.1"]).ends(Status::Pass).with(events)
}
fn link(host: &str, state: &str, generation: u64) -> Value {
    json!({"k": "link", "host": host, "state": state, "generation": generation})
}
fn frame(host: &str, generation: u64, marks: &[&str]) -> Value {
    json!({"k": "frame", "host": host, "generation": generation, "columns": 80, "rows": 24, "marks": marks})
}
fn did(did: &str) -> Value {
    json!({"k": "host", "host": "h1", "did": did})
}
fn drawn(part: &str, text: &str) -> Value {
    json!({"k": "drawn", "part": part, "text": text, "rect": {"x": 1, "y": 1, "w": 90, "h": 20}})
}

#[test]
fn a_host_is_connected_painted_and_receiving() {
    table(
        "arranged:link=h1+frame=h1+receives=h1",
        vec![
            ("there", Want::Good, "h1 is painted, 80 x 24", running(&[])),
            (
                "the link ended",
                Want::Bad,
                "h1 is Disconnected",
                running(&[link("h1", "disconnected", 4)]),
            ),
            (
                "an old picture",
                Want::Bad,
                "old picture",
                running(&[link("h1", "connected", 5)]),
            ),
            (
                "another host is shown",
                Want::Bad,
                "h2 is on the screen",
                running(&[frame("h2", 9, &[])]),
            ),
            (
                "it received nothing",
                Want::Bad,
                "received nothing",
                running(&[]).without(|e| matches!(e, Event::Request { .. })),
            ),
        ],
    );
    table(
        "arranged:link=h1b+row=h1b",
        vec![
            (
                "behind",
                Want::Good,
                "h1b has a row",
                running(&[link("h1b", "connected", 6), drawn("row:h1b", "h1b")]),
            ),
            (
                "never connected",
                Want::Bad,
                "never connected",
                running(&[drawn("row:h1b", "h1b")]),
            ),
            (
                "no row",
                Want::Bad,
                "has no row",
                running(&[link("h1b", "connected", 6)]),
            ),
            (
                "scrolled out",
                Want::Bad,
                "cannot be seen",
                running(&[
                    link("h1b", "connected", 6),
                    json!({"k": "drawn", "part": "row:h1b", "text": "h1b", "rect": {"x": 0, "y": 0, "w": 0, "h": 0}}),
                ]),
            ),
        ],
    );
}

#[test]
fn tabs_have_names_and_each_showed_its_own_text() {
    let tabs = |names: [&str; 3]| -> Vec<Value> {
        let tabs = names.iter().enumerate();
        tabs.map(|(index, name)| drawn(&format!("tab:h1/t{}", index + 1), name))
            .collect()
    };
    let shown = || [frame("h1", 4, &["h1/t1"]), frame("h1", 4, &["h1/t2"])];
    table("arranged:tabs=h1:3+mark=h1/t2", vec![
        ("three", Want::Good, "3 tabs", running(&tabs(["a", "b", "c"])).with(&shown())),
        ("two share a name", Want::Bad, "3 tabs with 2 names", running(&tabs(["a", "b", "b"])).with(&shown())),
        ("one is gone", Want::Bad, "2 tabs", running(&tabs(["a", "b", "c"])).with(&shown())
            .with(&[json!({"k": "drawn", "part": "tab:h1/t3"})])),
        ("one was never shown", Want::Bad, "h1/t2 was never painted", running(&tabs(["a", "b", "c"])).with(&shown()[..1])),
        ("under the veil", Want::Bad, "never painted", running(&tabs(["a", "b", "c"])).with(&[
            json!({"k": "frame", "host": "h1", "generation": 4, "columns": 8, "rows": 2, "marks": ["h1/t2"], "kept": true})])),
    ]);
}

#[test]
fn a_host_did_its_part() {
    table(
        "arranged:did=h1:shell cat",
        vec![
            (
                "done",
                Want::Good,
                "did shell cat",
                running(&[did("shell cat")]),
            ),
            (
                "failed",
                Want::Bad,
                "could not do",
                running(&[did("failed shell cat")]),
            ),
            (
                "failed afterwards",
                Want::Bad,
                "could not do",
                running(&[did("shell cat"), did("failed shell cat")]),
            ),
            ("in the gesture before", Want::Bad, "did not do", {
                let mut story = story(&["x/1.1"]);
                story.events.push(event(did("shell cat")));
                story.ends(Status::Pass)
            }),
        ],
    );
    let agent = |text: &str| drawn("row:h1/agent/p1", text);
    table(
        "arranged:agent=h1:p1:working",
        vec![
            (
                "working",
                Want::Good,
                "shown as working",
                running(&[agent("one · Working · t1")]),
            ),
            (
                "another state",
                Want::Bad,
                "not shown as working",
                running(&[agent("one · Idle · t1")]),
            ),
            ("out of sight", Want::Open, "cannot be seen", running(&[])),
        ],
    );
}

#[test]
fn a_host_says_what_it_is() {
    let hello = |parts: Value| running(&[]).change(|e| matches!(e, Event::Hello { .. }), parts);
    table(
        "host_hello:h1",
        vec![
            (
                "right",
                Want::Good,
                "practice host h1: Herdr 1 0.9.0, protocol 3, codecs zstd",
                running(&[]),
            ),
            (
                "no version",
                Want::Bad,
                "no version",
                hello(json!({"version": ""})),
            ),
            (
                "no codec",
                Want::Bad,
                "no codec",
                hello(json!({"codecs": []})),
            ),
            (
                "another Herdr",
                Want::Bad,
                "says it is Herdr 2",
                hello(json!({"kind": "herdr2"})),
            ),
            (
                "never connected",
                Want::Open,
                "never connected",
                running(&[]).without(|e| matches!(e, Event::Hello { .. })),
            ),
        ],
    );
    table(
        "host_search:h1",
        vec![
            ("offered", Want::Good, "yes", running(&[])),
            (
                "not offered",
                Want::Bad,
                "no",
                hello(json!({"methods": []})),
            ),
        ],
    );
    let shown = |prefix: &str, from: &str| {
        let mut header = super::story::header();
        header.prefix = Some(prefix.into());
        header.prefix_from = Some(from.into());
        let mut story = running(&[]);
        story.events.push(Event::Header(Box::new(header)));
        story
    };
    table(
        "host_prefix:h1=ctrl-a",
        vec![
            (
                "the host's",
                Want::Good,
                "ctrl-a, from the host",
                shown("ctrl-a", "host"),
            ),
            (
                "the default",
                Want::Bad,
                "ctrl-b (default)",
                shown("ctrl-b", "default"),
            ),
            (
                "right by chance",
                Want::Bad,
                "ctrl-a (default)",
                shown("ctrl-a", "default"),
            ),
            ("not shown", Want::Open, "not on the screen", running(&[])),
        ],
    );
}

#[test]
fn every_change_of_an_agent_is_painted_in_time() {
    let states = ["working", "blocked", "done"];
    let row = |state: &str| drawn("row:h1/agent/p1", &format!("one · {state} · t1"));
    let changes = |delays: [u64; 3]| {
        states
            .iter()
            .zip(delays)
            .fold(running(&[]), |story, (state, delay)| {
                story.after(500, did(&format!("agent p1 {state}"))).after(
                    delay,
                    row(if *state == "blocked" {
                        "Needs you"
                    } else {
                        state
                    }),
                )
            })
    };
    table(
        "delays:h1/p1=3",
        vec![
        ("in time", Want::Good, "40, 30, 90 ms; median 40, longest 90", changes([40, 30, 90])),
        ("one is never painted", Want::Bad, "change 2 (blocked)", changes([40, 30, 90]).without(
            |e| matches!(e, Event::Drawn { text: Some(text), .. } if text.contains("Needs you")))),
        ("one takes too long", Want::Bad, "change 2", changes([40, 6000, 90])),
        ("too few", Want::Open, "2 of 3", changes([40, 30, 90]).without(
            |e| matches!(e, Event::Drawn { text: Some(text), .. } if text.contains("done"))
                || matches!(e, Event::Host { did, .. } if did.contains("done")))),
        ("none yet", Want::Open, "0 of 3", running(&[])),
    ],
    );
}

const KEYS: [&str; 15] = [
    "esc",
    "tab",
    "ctrl",
    "alt",
    "cmd",
    "backtick",
    "caret",
    "backslash",
    "less",
    "greater",
    "pipe",
    "arrows",
    "paste",
    "more",
    "hide",
];

/// An iPad mini in portrait with the English keyboard, the row above it, the
/// status bar or the pager above that.
fn keyboard(panes: usize) -> Story {
    let place = |x: usize, y: u32, w: u32, h: u32| json!({"x": x, "y": y, "w": w, "h": h});
    let mut events = vec![
        json!({"k": "geometry", "width": 744, "height": 1133, "columns": 80, "rows": 24,
            "terminal": place(0, 30, 744, 600)}),
        json!({"k": "keyboard", "placement": "docked", "frame": place(0, 733, 744, 400),
            "hardware": false, "language": "en-US"}),
        json!({"k": "screen", "key": "layout.panes", "value": vec![json!({}); panes]}),
        json!({"k": "drawn", "part": "key_row", "rect": place(0, 733, 744, 44)}),
        json!({"k": "drawn", "part": "status_bar", "rect": place(0, if panes == 1 { 709 } else { 657 }, 744, 24)}),
    ];
    events.extend(KEYS.iter().enumerate().map(|(index, key)| {
        let title = match *key {
            "caret" => "^",
            name => name,
        };
        json!({"k": "drawn", "part": format!("key_row:{key}"), "text": title,
            "rect": place(4 + index * 49, 735, 46, 40)})
    }));
    if panes > 1 {
        events.push(json!({"k": "drawn", "part": "pager", "rect": place(0, 681, 744, 52)}));
    }
    running(&events)
}
fn part(name: &'static str) -> impl Fn(&Event) -> bool {
    move |event| matches!(event, Event::Drawn { part, .. } if part == name)
}
fn keyboard_event(event: &Event) -> bool {
    matches!(event, Event::Keyboard { .. })
}

#[test]
fn the_row_lies_on_the_keyboard_with_the_bands_above() {
    let rect = |y: u32| json!({"rect": {"x": 0, "y": y, "w": 744, "h": 44}});
    table(
        "key_row:on_keyboard",
        vec![
            (
                "UIKit counts it in",
                Want::Good,
                "15 keys, 0.0 pt",
                keyboard(2),
            ),
            (
                "UIKit leaves it out",
                Want::Good,
                "0.0 pt",
                keyboard(2).change(part("key_row"), rect(689)),
            ),
            (
                "it floats",
                Want::Bad,
                "20.0 pt off",
                keyboard(2).change(part("key_row"), rect(753)),
            ),
            (
                "a key is missing",
                Want::Bad,
                "14 keys",
                keyboard(2).without(part("key_row:tab")),
            ),
            (
                "no row",
                Want::Bad,
                "no row",
                keyboard(2).change(part("key_row"), json!({"rect": null})),
            ),
            ("one pane", Want::Open, "1 panes, not 2", keyboard(1)),
            (
                "landscape",
                Want::Open,
                "not in portrait",
                keyboard(2).change(
                    |e| matches!(e, Event::Geometry { .. }),
                    json!({"width": 1133, "height": 744}),
                ),
            ),
            (
                "a hardware keyboard",
                Want::Open,
                "hardware keyboard",
                keyboard(2).change(keyboard_event, json!({"hardware": true})),
            ),
            (
                "floating",
                Want::Open,
                "no docked keyboard",
                keyboard(2).change(keyboard_event, json!({"placement": "floating"})),
            ),
        ],
    );
    table(
        "key_row:pager",
        vec![
            ("above", Want::Good, "0.0 pt between the pager", keyboard(2)),
            (
                "a gap",
                Want::Bad,
                "12.0 pt between",
                keyboard(2).change(
                    part("pager"),
                    json!({"rect": {"x": 0, "y": 669, "w": 744, "h": 52}}),
                ),
            ),
            (
                "under the row",
                Want::Bad,
                "-20.0 pt",
                keyboard(2).change(
                    part("pager"),
                    json!({"rect": {"x": 0, "y": 701, "w": 744, "h": 52}}),
                ),
            ),
            (
                "none",
                Want::Bad,
                "pager was not painted",
                keyboard(2).without(part("pager")),
            ),
            (
                "both hang above the keyboard",
                Want::Bad,
                "off the keyboard",
                keyboard(2).change(part("key_row"), rect(633)).change(
                    part("pager"),
                    json!({"rect": {"x": 0, "y": 581, "w": 744, "h": 52}}),
                ),
            ),
        ],
    );
    table("key_row:no_gap", vec![
        ("none", Want::Good, "no band, 0.0 pt", keyboard(1)),
        ("an empty band", Want::Bad, "52.0 pt", keyboard(1).change(part("status_bar"), json!({"rect": {"x": 0, "y": 657, "w": 744, "h": 24}}))),
        ("the pager stays", Want::Bad, "pager is there", keyboard(1).with(&[
            json!({"k": "drawn", "part": "pager", "rect": {"x": 0, "y": 681, "w": 744, "h": 52}})])),
        ("two panes", Want::Open, "2 panes, not 1", keyboard(2)),
        ("the pager of the process before", Want::Good, "no band", {
            let pager = json!({"k": "drawn", "part": "pager", "rect": {"x": 0, "y": 681, "w": 744, "h": 52}});
            let mut story = keyboard(1);
            story.events.splice(1..1, [event(pager), event(json!({"k": "launch", "pid": 8}))]);
            story
        }),
        ("the row still slides in", Want::Bad, "off the keyboard", keyboard(1)
            .change(part("key_row"), json!({"rect": {"x": 0, "y": 1131, "w": 744, "h": 2}}))
            .change(part("status_bar"), json!({"rect": {"x": 0, "y": 1107, "w": 744, "h": 24}}))),
    ]);
    table(
        "key_row:status",
        vec![
            (
                "right above",
                Want::Good,
                "0.0 pt above the keys",
                keyboard(1),
            ),
            (
                "behind the keys",
                Want::Bad,
                "-24.0 pt",
                keyboard(1).change(
                    part("status_bar"),
                    json!({"rect": {"x": 0, "y": 733, "w": 744, "h": 24}}),
                ),
            ),
            (
                "the row floats",
                Want::Bad,
                "off the keyboard",
                keyboard(1).change(part("key_row"), rect(753)),
            ),
        ],
    );
}

#[test]
fn the_small_ipads_row_has_fifteen_equal_keys() {
    let key = |x: f64, w: f64| json!({"rect": {"x": x, "y": 735, "w": w, "h": 40}});
    let on = |change: fn(&mut Story)| {
        let mut story = keyboard(1);
        change(&mut story);
        story
    };
    for name in [
        "mini_on_keyboard",
        "mini_widths",
        "mini_apart",
        "mini_whole",
        "mini_ctrl",
    ] {
        table(
            &format!("key_row:{name}"),
            vec![
                ("right", Want::Good, "", keyboard(1)),
                (
                    "a big iPad",
                    Want::Open,
                    "no iPad mini",
                    on(|s| s.kept().build.model = "iPad17,4".into()),
                ),
                (
                    "a Simulator of one",
                    Want::Open,
                    "no iPad mini",
                    on(|s| s.kept().build.environment = Environment::Simulator),
                ),
                (
                    "another keyboard",
                    Want::Open,
                    "not the English",
                    keyboard(1).change(keyboard_event, json!({"language": "ja-JP"})),
                ),
            ],
        );
    }
    table(
        "key_row:mini_widths",
        vec![
            (
                "one is wider",
                Want::Bad,
                "46.0 to 52.0",
                keyboard(1).change(part("key_row:hide"), key(690., 52.)),
            ),
            (
                "rounded",
                Want::Good,
                "46.0 to 46.7",
                keyboard(1).change(part("key_row:hide"), key(690., 46.7)),
            ),
        ],
    );
    table(
        "key_row:mini_apart",
        vec![(
            "two overlap",
            Want::Bad,
            "overlap",
            keyboard(1).change(part("key_row:tab"), key(20., 46.)),
        )],
    );
    table(
        "key_row:mini_whole",
        vec![
            (
                "one leaves the row",
                Want::Bad,
                "hide reaches out",
                keyboard(1).change(part("key_row:hide"), key(720., 46.)),
            ),
            (
                "a title is shortened",
                Want::Bad,
                "paste or its title",
                keyboard(1).change(part("key_row:paste"), json!({"whole": false})),
            ),
        ],
    );
    table(
        "key_row:mini_ctrl",
        vec![
            (
                "it reads like the caret",
                Want::Bad,
                "Some(\"^\")",
                keyboard(1).change(part("key_row:ctrl"), json!({"text": "^"})),
            ),
            (
                "no title",
                Want::Bad,
                "None",
                keyboard(1).change(part("key_row:ctrl"), json!({"text": null})),
            ),
            (
                "the caret reads another",
                Want::Bad,
                "caret key reads",
                keyboard(1).change(part("key_row:caret"), json!({"text": "ctrl"})),
            ),
        ],
    );
}
