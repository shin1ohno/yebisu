//! What is in the record besides the results: copies, devices, destinations, facts.
use super::story::{Story, Want, story, table};
use serde_json::{Value, json};
use yebisu_check::result::Status;

fn plain() -> Story {
    story(&["x/1.1"])
}
fn done(story: Story) -> Story {
    story.ends(Status::Pass)
}
fn copied(text: Option<&str>, own: bool) -> Value {
    json!({"k": "clipboard", "change": 3, "text": text, "own": own})
}
fn touch(pointer: &str) -> Value {
    json!({"k": "touch", "phase": "began", "pointer": pointer, "x": 9, "y": 9})
}
fn key(origin: &str) -> Value {
    json!({"k": "key", "phase": "down", "chord": "a", "origin": origin, "outcome": "terminal"})
}
fn fact(key: &str, value: Value) -> Value {
    json!({"k": "screen", "key": key, "value": value})
}

#[test]
fn a_copy_of_yebisus_has_its_text() {
    table(
        "copies:x/1.",
        vec![
            (
                "two",
                Want::Good,
                r#""日本", "語 ABC""#,
                done(plain().with(&[copied(Some("日本"), true), copied(Some("語 ABC"), true)])),
            ),
            (
                "no text",
                Want::Bad,
                "has no text",
                done(plain().with(&[copied(Some("日本"), true), copied(None, true)])),
            ),
            (
                "withheld",
                Want::Bad,
                "has no text",
                done(plain().with(&[copied(Some("withheld"), true)])),
            ),
            (
                "another app's",
                Want::Open,
                "nothing was copied",
                done(plain().with(&[copied(None, false)])),
            ),
        ],
    );
}

#[test]
fn the_devices_are_those_that_took_part() {
    table(
        "devices:x/1.",
        vec![
            (
                "both",
                Want::Good,
                "pointer finger and trackpad, keys hardware",
                done(plain().with(&[touch("finger"), touch("trackpad"), key("hardware")])),
            ),
            (
                "only the app",
                Want::Open,
                "no pointer and no key",
                done(plain().with(&[touch("synthetic"), key("synthetic")])),
            ),
            (
                "on the card",
                Want::Open,
                "no pointer and no key",
                done(plain().with(
                    &[json!({"k": "touch", "phase": "began", "pointer": "finger",
                    "x": 9, "y": 9, "on": "card"})],
                )),
            ),
        ],
    );
}

#[test]
fn every_input_has_its_destination() {
    let to = |host: &str, pane: &str| json!({"k": "received", "at": {"host": host, "pane": pane}, "what": {"text": "a"}});
    table(
        "destinations:x/1.",
        vec![
            (
                "two panes",
                Want::Good,
                "h1/p1 2, h1/popup 1",
                done(plain().with(&[to("h1", "p1"), to("h1", "popup"), to("h1", "p1")])),
            ),
            (
                "no pane",
                Want::Bad,
                "names no pane",
                done(plain().with(&[to("h1", "")])),
            ),
            (
                "no input",
                Want::Open,
                "no host got any input",
                done(plain().with(&[key("hardware")])),
            ),
        ],
    );
}

#[test]
fn a_fact_is_known_when_the_turn_begins_or_in_it() {
    let status = |text: Value| fact("mode.status", text);
    table(
        "facts:mode.status+mode.report_keys@x/1.",
        vec![
            (
                "one known before, one that changes",
                Want::Good,
                "mode.status Ready then Paused, mode.report_keys true",
                done(
                    plain()
                        .before_the_turn(status(json!("Ready")))
                        .before_the_turn(fact("mode.report_keys", json!(true)))
                        .with(&[status(json!("Paused"))]),
                ),
            ),
            (
                "one is missing",
                Want::Bad,
                "mode.report_keys is not in the record",
                done(plain().with(&[status(json!("Ready"))])),
            ),
            (
                "one is withheld",
                Want::Bad,
                "mode.status is withheld",
                done(plain().with(&[status(json!("withheld"))])),
            ),
        ],
    );
    for wrong in [
        "facts:mode.status",
        "facts:mode.status@nothing",
        "facts:status@x/1.",
    ] {
        assert!(
            yebisu_check::review::knows(wrong).is_some_and(|known| known.is_err()),
            "{wrong}"
        );
    }
}
