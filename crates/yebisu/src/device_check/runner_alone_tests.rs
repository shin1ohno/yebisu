//! Stages that cost the owner nothing: they begin without a page, go on when a
//! check failed or the app could not arrange something, and leave what they
//! found in the results.
use super::*;
use crate::device_check::bench_tests::{Bench, catalog, poll_ahead, press, wait};
use gpui::{Entity, TestAppContext, VisualTestContext};
use serde_json::{Value, json};
use std::time::Duration;

/// A page, two gestures that the app does alone without one, and then the hand.
fn alone(first: &Value, second: &Value) -> Catalog {
    let gesture = |id: &str, stage: &str, parts: &Value| {
        let mut gesture = json!({"id": id, "stage": stage, "title": id, "steps": ["x"],
            "seconds": 3, "alone": true});
        for (name, part) in parts.as_object().into_iter().flatten() {
            gesture[name] = part.clone();
        }
        gesture
    };
    let claim = |item: &str, name: &str| {
        json!([{"items": [item], "say": "x", "source": "auto",
            "checks": [{"check": "auto", "name": name}]}])
    };
    let mut last = json!({"alone": false, "prepare": [{"do": "auto", "name": "fork_pin"}]});
    last["claims"] = json!([{"items": ["l/1"], "say": "x", "source": "hand",
        "checks": [{"check": "seen", "what": {"is": "any_input"}, "times": {"at_least": 1}}]}]);
    let mut start = json!({"prepare": [{"do": "auto", "name": "fork_pin"}]});
    start["claims"] = claim("s/1", "fork_pin");
    let stage = |id: &str, setup: &[&str]| json!({"id": id, "title": id, "setup": setup});
    let text = json!({"id": "alone",
        "stages": [stage("start", &["x"]), stage("alone", &[]), stage("hand", &["x"])],
        "gestures": [gesture("first", "start", &start), gesture("a", "alone", first),
            gesture("b", "alone", second), gesture("c", "hand", &last)]});
    Catalog::parse(&text.to_string()).unwrap_or_else(|error| panic!("{error}"))
}

fn checked(item: &str, name: &str, prepare: Value) -> Value {
    json!({"prepare": prepare, "claims": [{"items": [item], "say": "x", "source": "auto",
        "checks": [{"check": "auto", "name": name}]}]})
}

/// One press on the first page, and then nobody does anything.
fn run_to_the_hand(
    catalog: Catalog,
    bench: &Bench,
    cx: &mut TestAppContext,
) -> Vec<(String, String, String)> {
    let (view, cx) = bench.launch(catalog, cx);
    press(&view, cx, Press::Begin);
    press(&view, cx, Press::Ready);
    let arrived = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        view.update(cx, |this, _| {
            let run = this.device_check.run();
            run.and_then(|run| run.gesture().map(|gesture| gesture.id.clone()))
        })
    };
    for second in 0..120 {
        if arrived(&view, cx).as_deref() == Some("c") {
            break;
        }
        poll_ahead(&view, cx, Duration::from_secs(second));
        cx.executor().advance_clock(Duration::from_millis(250));
        cx.run_until_parked();
    }
    assert_eq!(
        arrived(&view, cx).as_deref(),
        Some("c"),
        "it did not go on by itself"
    );
    let phase = view.update(cx, |this, _| {
        this.device_check.run().map(|run| run.phase.clone())
    });
    assert_eq!(phase, Some(Phase::Setup), "the hand's stage has its page");
    wait(&view, cx, "the results", |this| {
        this.device_check.store.as_ref().is_some_and(Store::idle)
    });
    let claims = bench.results()["claims"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    claims
        .iter()
        .map(|claim| {
            (
                text(&claim["items"][0]),
                text(&claim["status"]),
                text(&claim["why"]),
            )
        })
        .collect()
}

#[gpui::test]
fn it_goes_on_whatever_was_found(cx: &mut TestAppContext) {
    let bench = Bench::new("alone-goes-on");
    // A host test has no bundle and is no device.
    let catalog = alone(
        &checked("a/1", "device", json!([{"do": "auto", "name": "device"}])),
        &checked("b/1", "profile", json!([{"do": "auto", "name": "profile"}])),
    );
    let found = run_to_the_hand(catalog, &bench, cx);
    let statuses: Vec<(&str, &str)> = found
        .iter()
        .map(|(item, status, _)| (&**item, &**status))
        .collect();
    assert_eq!(
        statuses,
        [("s/1", "pass"), ("a/1", "fail"), ("b/1", "not_observed")]
    );
    assert_eq!(found[2].2, "no app bundle", "the reason is in the results");
}

/// The app cannot open such a host. Nobody is asked to press "again".
#[gpui::test]
fn it_goes_on_when_the_app_could_not_arrange_it(cx: &mut TestAppContext) {
    let bench = Bench::new("alone-broken");
    let broken = json!([{"do": "copy_image", "width": 9000, "height": 1},
        {"do": "auto", "name": "fork_pin"}]);
    let catalog = alone(
        &checked("a/1", "fork_pin", broken),
        &checked(
            "b/1",
            "fork_pin",
            json!([{"do": "auto", "name": "fork_pin"}]),
        ),
    );
    let found = run_to_the_hand(catalog, &bench, cx);
    let statuses: Vec<(&str, &str)> = found
        .iter()
        .map(|(item, status, _)| (&**item, &**status))
        .collect();
    assert_eq!(
        statuses,
        [("s/1", "pass"), ("a/1", "not_observed"), ("b/1", "pass")]
    );
}

/// The bench's own gestures still wait for the owner with their failures.
#[test]
fn only_gestures_that_say_so_are_alone() {
    assert!(catalog().gestures.iter().all(|gesture| !gesture.alone));
    let shipped = Catalog::shipped().unwrap_or_else(|error| panic!("{error}"));
    let build = shipped
        .gestures
        .iter()
        .find(|gesture| gesture.id == "start.build");
    assert!(
        build.is_some_and(|gesture| !gesture.alone),
        "a dirty build has to be seen first"
    );
    for stage in &shipped.stages {
        let gestures = shipped
            .gestures
            .iter()
            .filter(|gesture| gesture.stage == stage.id);
        let alone = gestures.clone().filter(|gesture| gesture.alone).count();
        assert!(
            alone == 0 || alone == gestures.count(),
            "{} mixes both",
            stage.id
        );
        assert_eq!(stage.setup.is_empty(), alone > 0, "{}", stage.id);
    }
}
