//! What the app did alone in the gesture that asks, and what the file says of the
//! session as a whole.
use super::story::{DATE, SHA, Story, Want, story, table};
use serde_json::{Value, json};
use yebisu_check::{
    event::{Event, Kind},
    result::{Environment, Kept, Status},
};

fn running(events: &[Value]) -> Story {
    story(&["x/1.1"]).ends(Status::Pass).with(events)
}
fn done(story: Story) -> Story {
    story.ends(Status::Pass)
}
fn plain() -> Story {
    story(&["x/1.1"])
}
fn with(change: impl Fn(&mut Kept)) -> Story {
    let mut story = running(&[]);
    change(story.kept());
    story
}

#[test]
fn the_file_names_the_build_and_the_launch() {
    table(
        "kept:fork",
        vec![
            ("right", Want::Good, SHA, running(&[])),
            ("missing", Want::Bad, "is", with(|k| k.build.fork.clear())),
            (
                "a branch",
                Want::Bad,
                "main",
                with(|k| k.build.fork = "main".into()),
            ),
            ("no file", Want::Open, "no results", {
                let mut s = running(&[]);
                s.results = None;
                s
            }),
        ],
    );
    table(
        "kept:version",
        vec![
            ("right", Want::Good, "0.1.1 (2)", running(&[])),
            (
                "without the bundle",
                Want::Bad,
                "0.1.1",
                with(|k| k.build.version = "0.1.1".into()),
            ),
            (
                "no number",
                Want::Bad,
                "without",
                with(|k| k.build.version = "0.1.1 ()".into()),
            ),
        ],
    );
    table(
        "kept:launch",
        vec![
            ("right", Want::Good, "process 7", running(&[])),
            (
                "no number",
                Want::Bad,
                "no process number",
                running(&[]).change(|e| matches!(e, Event::Launch { .. }), json!({"pid": 0})),
            ),
            (
                "no launch",
                Want::Bad,
                "no launch",
                running(&[]).without(|e| matches!(e, Event::Launch { .. })),
            ),
            ("no date", Want::Bad, "no date", with(|k| k.started.clear())),
        ],
    );
}

#[test]
fn a_run_has_its_date_its_device_and_its_system() {
    let on = |environment: Environment, model: &str, os: &str| {
        let mut story = done(plain());
        let build = &mut story.kept().build;
        (build.environment, build.model, build.os) = (environment, model.into(), os.into());
        story
    };
    table(
        "date:x/1.",
        vec![
            ("right", Want::Good, DATE, done(plain())),
            (
                "missing",
                Want::Bad,
                "the date is",
                done(plain().header(|h| h.date.clear())),
            ),
        ],
    );
    table(
        "model:x/1.",
        vec![
            ("an iPad", Want::Good, "iPad16,1", done(plain())),
            (
                "a Mac",
                Want::Good,
                "Mac15,3",
                on(Environment::Mac, "Mac15,3", "26.1"),
            ),
            (
                "a Mac mini with an M1",
                Want::Good,
                "Macmini9,1",
                on(Environment::Mac, "Macmini9,1", "26.1"),
            ),
            (
                "the name of a Mac",
                Want::Bad,
                "no model of Mac",
                on(Environment::Mac, "Macmini of Anna,1", "26.1"),
            ),
            (
                "a Mac that says it is an iPad",
                Want::Bad,
                "no model of Mac",
                on(Environment::Mac, "iPad16,1", "26.1"),
            ),
            (
                "the owner's name",
                Want::Bad,
                "no model of iPad",
                on(Environment::Device, "Anna's iPad", "26.1"),
            ),
            (
                "a Simulator",
                Want::Bad,
                "no device",
                on(Environment::Simulator, "iPad16,1", "26.1"),
            ),
            (
                "missing",
                Want::Bad,
                "no model",
                on(Environment::Device, "", "26.1"),
            ),
        ],
    );
    table(
        "system:x/1.",
        vec![
            ("an iPad", Want::Good, "iPadOS 26.1", done(plain())),
            (
                "a Mac",
                Want::Good,
                "macOS 26.1",
                on(Environment::Mac, "Mac15,3", "26.1"),
            ),
            (
                "missing",
                Want::Bad,
                "version of iPadOS",
                on(Environment::Device, "iPad16,1", ""),
            ),
            (
                "a host test",
                Want::Bad,
                "no device",
                on(Environment::HostTest, "", ""),
            ),
        ],
    );
}

#[test]
fn a_run_on_herdr_2_met_no_other_host() {
    let two = || {
        plain()
            .change(
                |e| matches!(e, Event::Hello { .. }),
                json!({"host": "h2", "kind": "herdr2"}),
            )
            .header(|h| {
                h.host = "h2".into();
                h.kind = Some(Kind::Herdr2);
            })
    };
    let received = |host: &str| json!({"k": "received", "at": {"host": host, "pane": "p1"}, "what": {"text": "a"}});
    table(
        "herdr2:x/1.",
        vec![
            (
                "right",
                Want::Good,
                "Herdr 2",
                done(two().with(&[received("h2")])),
            ),
            ("Herdr 1", Want::Bad, "not one of Herdr 2", done(plain())),
            (
                "the prepared host",
                Want::Open,
                "no practice host",
                done(two().header(|h| {
                    h.host = "saved".into();
                    h.kind = None;
                })),
            ),
            (
                "another host got input",
                Want::Bad,
                "h1 took part too",
                done(two().with(&[received("h1")])),
            ),
        ],
    );
    table(
        "reports_on:x/1.",
        vec![
            (
                "on",
                Want::Good,
                "in force",
                done(
                    plain()
                        .header(|h| (h.report_all, h.host_report_all) = (Some(true), Some(true))),
                ),
            ),
            (
                "the app never heard",
                Want::Bad,
                "the app Some(false)",
                done(plain().header(|h| h.host_report_all = Some(true))),
            ),
            (
                "nobody asked",
                Want::Bad,
                "the host has Some(false)",
                done(plain()),
            ),
        ],
    );
}

#[test]
fn the_settings_say_how_they_were_saved_on_each_return() {
    let status = |text: &str| json!({"k": "screen", "key": "mode.settings.status", "value": text});
    let back = || json!({"k": "lifecycle", "phase": "active", "utc": 1});
    let launch = || json!({"k": "launch", "pid": 8});
    table(
        "settings_state:x/1.",
        vec![
            (
                "saved",
                Want::Good,
                "2 returns, 0 settings errors",
                done(plain().with(&[
                    back(),
                    status("saving"),
                    status("saved"),
                    launch(),
                    status("saved"),
                ])),
            ),
            (
                "as before",
                Want::Good,
                "1 returns, 0",
                done(plain().with(&[status("saved"), back()])),
            ),
            (
                "failed",
                Want::Good,
                "2 returns, 1 settings errors",
                done(plain().with(&[back(), status("saved"), launch(), status("failed")])),
            ),
            (
                "never read",
                Want::Open,
                "not read",
                done(plain().with(&[back()])),
            ),
            (
                "the new process did not say",
                Want::Open,
                "not read",
                done(plain().with(&[status("saved"), launch()])),
            ),
            (
                "only the new process said",
                Want::Open,
                "not read",
                done(plain().with(&[back(), launch(), status("saved")])),
            ),
            (
                "still saving",
                Want::Open,
                "saving",
                done(plain().with(&[status("saving"), back()])),
            ),
            (
                "never left",
                Want::Open,
                "never left",
                done(plain().with(&[status("saved")])),
            ),
        ],
    );
}

fn did(did: &str) -> Value {
    json!({"k": "host", "host": "h1", "did": did})
}
fn app(on: bool) -> Value {
    json!({"k": "screen", "key": "mode.report_keys", "value": on})
}
fn key(phase: &str) -> Value {
    json!({"k": "received", "at": {"host": "h1", "pane": "p1"}, "what": {"key": {"chord": "up", "phase": phase}}})
}

#[test]
fn the_app_follows_each_switch_of_the_key_reports() {
    let on = [did("report_keys"), app(true), key("down"), key("up")];
    let off = [did("report_keys off"), app(false), key("down")];
    table(
        "reports_follow:h1",
        vec![
            (
                "each",
                Want::Good,
                "3 switches",
                running(&on).with(&off).with(&on),
            ),
            ("on since before the turn", Want::Good, "2 switches", {
                let mut story = story(&["x/1.1"]);
                story.events.insert(3, super::story::event(app(true)));
                let ran = story.ends(Status::Pass);
                ran.with(&[on[0].clone(), on[2].clone(), on[3].clone()])
                    .with(&off)
            }),
            ("one way only", Want::Open, "both ways", running(&on)),
            (
                "the app did not hear it",
                Want::Open,
                "did not follow off",
                running(&on).with(&[off[0].clone(), off[2].clone()]),
            ),
            (
                "no key",
                Want::Open,
                "no key arrived",
                running(&on).with(&off[..2]),
            ),
            (
                "a release while off",
                Want::Bad,
                "1 releases while the reports were off",
                running(&on).with(&off).with(&[key("up")]),
            ),
            (
                "no release while on",
                Want::Bad,
                "0 releases while the reports were on",
                running(&on[..3]).with(&off),
            ),
            (
                "twice",
                Want::Bad,
                "2 presses",
                running(&on).with(&off).with(&[key("down")]),
            ),
        ],
    );
}

#[test]
fn a_large_picture_is_made_smaller() {
    let read = |size: u64, kind: &str| json!({"k": "pasteboard_read", "by": "paste_image", "got": {"kind": kind, "size": size, "own": true}});
    let image = |bytes: u64, width: u32, height: u32| {
        json!({"k": "received", "at": {"host": "h1", "pane": "p1"},
        "what": {"image": {"bytes": bytes, "width": width, "height": height}}})
    };
    // The gesture that asks puts a picture of this size on the pasteboard.
    let put = |side: u32, mut story: Story| {
        story.catalog["gestures"][1]["prepare"] =
            json!([{"do": "copy_image", "width": side, "height": side, "noise": true}]);
        story
    };
    table(
        "image_read:2600x2600",
        vec![
            (
                "the session's own picture is of another size",
                Want::Bad,
                "9000 x 9000",
                put(9000, running(&[read(20_000_000, "image")])),
            ),
            (
                "another app's picture",
                Want::Open,
                "not the session's",
                put(2600, running(&[read(20_000_000, "image")])).change(
                    |e| matches!(e, Event::PasteboardRead { .. }),
                    json!({"got": {"kind": "image", "size": 20_000_000, "own": false}}),
                ),
            ),
            (
                "large",
                Want::Good,
                "image of 20000000 bytes, 6760000 pixels",
                put(2600, running(&[read(20_000_000, "image")])),
            ),
            (
                "small",
                Want::Bad,
                "16777216 bytes",
                put(2600, running(&[read(16_777_216, "image")])),
            ),
            (
                "too large",
                Want::Bad,
                "bytes",
                put(2600, running(&[read(134_217_728, "image")])),
            ),
            (
                "a text",
                Want::Bad,
                "text of",
                put(2600, running(&[read(20_000_000, "text")])),
            ),
            (
                "nothing",
                Want::Open,
                "did not read",
                put(2600, running(&[])),
            ),
        ],
    );
    table(
        "image_read:9000x9000",
        vec![(
            "too many pixels",
            Want::Bad,
            "too many",
            put(9000, running(&[read(20_000_000, "image")])),
        )],
    );
    table(
        "image_sent:2600x2600",
        vec![
            (
                "smaller",
                Want::Good,
                "9000000 bytes, 1300 x 1300",
                running(&[image(9_000_000, 1300, 1300)]),
            ),
            (
                "too many bytes",
                Want::Bad,
                "16777217 bytes",
                running(&[image(16_777_217, 1300, 1300)]),
            ),
            (
                "as it was",
                Want::Bad,
                "2600 x 2600",
                running(&[image(9_000_000, 2600, 2600)]),
            ),
            (
                "no picture",
                Want::Bad,
                "0 x 0",
                running(&[image(9_000_000, 0, 0)]),
            ),
            (
                "twice",
                Want::Bad,
                "2 images",
                running(&[image(1, 9, 9), image(1, 9, 9)]),
            ),
            ("none", Want::Open, "no image", running(&[])),
        ],
    );
}

/// Two sessions, each looked at for five seconds. The bar has only a mark for what
/// more there is to read; `first` and `late` stand behind it on the first host.
fn sessions(first: &str, late: &str) -> Story {
    let said = |part: &str, text: &str| json!({"k": "drawn", "part": part, "text": text, "rect": {"x": 0, "y": 0, "w": 90, "h": 20}});
    let line = |text: &str| said("status_line", text);
    let link =
        |host: &str| json!({"k": "link", "host": host, "state": "connected", "generation": 4});
    let frame = |host: &str| json!({"k": "frame", "host": host, "generation": 4, "columns": 80, "rows": 24});
    let dials = |count: u32| json!({"k": "screen", "key": "dialed.practice", "value": count});
    running(&[dials(2), line("connecting"), link("h1"), frame("h1")])
        .after(500, said("status_more", first))
        .after(4500, said("status_more", late))
        .after(500, dials(3))
        .with(&[
            json!({"k": "drawn", "part": "status_more"}),
            line("connecting"),
            frame("h2"),
            link("h2"),
        ])
        .after(500, line("h2 · Connected"))
        .after(4500, line("h2 · Connected · 9 ms"))
}

#[test]
fn a_new_session_asks_for_no_tap() {
    let right = || sessions("Paste queued", "Paste queued");
    let linked = |host: &'static str| move |event: &Event| matches!(event, Event::Link { host: at, .. } if at == host);
    table("quiet:h1,h2", vec![
        ("quiet", Want::Good, "2 new sessions", right()),
        ("a warning that stays", Want::Bad, "h1: the status says \"tap terminal\"", sessions("Text refused · tap terminal to type", "Paste queued")),
        ("a late one", Want::Bad, "input paused", sessions("Paste queued", "Text input paused · retiring")),
        ("in the line itself", Want::Bad, "input paused", right().change(
            |e| matches!(e, Event::Drawn { part, text: Some(text), .. } if part == "status_line" && text.contains("h2")), json!({"text": "Input paused"}))),
        ("a warning of the process before", Want::Good, "2 new sessions", {
            // This one never had anything behind the mark.
            let mut story = right().change(|e| matches!(e, Event::Drawn { part, .. } if part == "status_more"), json!({"part": "edit_bar"}));
            let old = json!({"k": "drawn", "part": "status_more", "text": "Text input paused"});
            story.events.splice(1..1, [super::story::event(old), super::story::event(json!({"k": "launch", "pid": 8}))]);
            story.gaps.iter_mut().for_each(|(at, _)| *at += 2);
            story
        }),
        ("connected before", Want::Open, "h2 was connected before", right().without(linked("h2"))),
        ("a text was composed", Want::Open, "composed or refused", right().with(&[json!({"k": "mark", "field": "terminal", "text": "a", "selected": null, "accepted": true})])),
        ("one is missing", Want::Open, "h2 was not on the screen", right().without(|e| matches!(e, Event::Frame { host, .. } if host == "h2"))),
        ("looked away", Want::Open, "long enough", right().without(|e| matches!(e, Event::Drawn { .. } | Event::Screen { .. }))),
    ]);
}
