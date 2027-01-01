//! What a UI test learns from the card. That it reaches `qa.state` only a
//! Simulator shows (`scripts/ios/session-check.py`).
use super::*;
use crate::device_check::{bench_tests::*, runner::Press, store::EVENTS};
use gpui::{Entity, TestAppContext, VisualTestContext};
use yebisu_check::event::{Event, parse_record};

fn told(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Value {
    view.update(cx, |this, cx| {
        this.poll_device_check(cx);
        facts(this, None)
    })
}

#[gpui::test]
fn the_card_says_which_page_and_whose_turn_it_is(cx: &mut TestAppContext) {
    let bench = Bench::new("qa-pages");
    let (view, cx) = bench.launch(catalog_from("look"), cx);
    let start = told(&view, cx);
    assert_eq!(start["page"], "start");
    assert_eq!(
        (&start["ready"], &start["unfinished"]),
        (&json!(true), &json!(false))
    );
    assert_eq!(start["seq"], Value::Null, "no session, no record");
    press(&view, cx, Press::Begin);
    let setup = told(&view, cx);
    assert_eq!(
        (&setup["page"], &setup["gesture"]),
        (&json!("setup"), &json!("look"))
    );
    press(&view, cx, Press::Ready);
    owners_turn(&view, cx);
    let open = told(&view, cx);
    assert_eq!(
        (&open["page"], &open["turn"]),
        (&json!("step"), &json!("open"))
    );
    assert_eq!(
        (&open["attempt"], &open["done"], &open["all"]),
        (&json!(1), &json!(0), &json!(3))
    );
    assert_eq!(open["claims"], json!([["waiting"]]));
    assert_eq!(open["alone"], false, "it waits for a hand");
    assert_eq!(
        open["asks"],
        json!([{"id": "where", "answered": false, "choices": ["below", "corner"]}])
    );
    looked();
    let answer = Press::Answer {
        question: "where".into(),
        choice: "corner".into(),
    };
    press(&view, cx, answer);
    let failed = told(&view, cx);
    assert_eq!(
        (&failed["turn"], &failed["asks"][0]["answered"]),
        (&json!("failed"), &json!(true))
    );
    assert_eq!(failed["claims"][0][0], "wrong");
    // It names a place in the record, and the answer stands before it.
    let seq = failed["seq"].as_u64().unwrap_or_default();
    wait(&view, cx, "the answer in the log", |_| {
        let log = parse_record(&read(&bench.session().join(EVENTS))).unwrap_or_default();
        log.iter().any(|event| event.seq == seq)
            && log
                .iter()
                .any(|event| event.seq <= seq && matches!(event.event, Event::Answer { .. }))
    });
}

/// The hand of a UI test has to keep away from a gesture of the app.
#[gpui::test]
fn the_card_says_that_a_gesture_needs_no_hand(cx: &mut TestAppContext) {
    let bench = Bench::new("qa-alone");
    let mut catalog = catalog_from("look");
    catalog.gestures[0].alone = true;
    let (view, cx) = bench.launch(catalog, cx);
    press(&view, cx, Press::Begin);
    press(&view, cx, Press::Ready);
    assert_eq!(told(&view, cx)["alone"], true);
}

#[gpui::test]
fn the_card_says_why_the_app_could_not_arrange_a_gesture(cx: &mut TestAppContext) {
    let bench = Bench::new("qa-broken");
    let (view, cx) = bench.launch(catalog_from("alone"), cx);
    press(&view, cx, Press::Begin);
    press(&view, cx, Press::Ready);
    wait(&view, cx, "the broken gesture", |this| {
        facts(this, None)["turn"] == "broken"
    });
    let why = told(&view, cx)["why"].clone();
    assert!(
        why.as_str().is_some_and(|why| why.contains("h1 is away")),
        "{why}"
    );
}

/// The rows are read for the questions about them, and for whether the card
/// hides one. Another host's are not told.
#[gpui::test]
fn only_a_practice_hosts_rows_are_told(cx: &mut TestAppContext) {
    let bench = Bench::new("qa-rows");
    let (view, cx) = bench.launch(catalog_from("type"), cx);
    let _wire = answer_dials(&view, cx);
    first_turn(&view, cx);
    cx.run_until_parked();
    let shown = told(&view, cx);
    let drawn = view.update(cx, |this, _| rows(this));
    let filled: Vec<&str> = drawn
        .iter()
        .map(|(_, text)| text.as_str())
        .filter(|text| !text.is_empty())
        .collect();
    assert!(!filled.is_empty(), "the practice host draws something");
    let told_rows: Vec<&str> = shown["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| row[0].as_str())
        .collect();
    assert_eq!(told_rows, filled);
    // The row with the cursor is where the cursor is drawn.
    let (cursor, line) = view.update(cx, |this, _| {
        let surface = this.terminal.live.surface.clone();
        let surface = surface.unwrap_or_else(|| panic!("no surface"));
        let line = surface.frame.cursor.as_ref().map(|cursor| cursor.y);
        (
            this.terminal.geometry.cursor(Some(&surface)),
            usize::from(line.unwrap_or_else(|| panic!("no cursor"))),
        )
    });
    assert!((cursor.top() - drawn[line].0.start).abs() < px(0.1));
    view.update(cx, |this, _| {
        this.terminal.reconnect.target = "owner@own-host".into();
        let shown = facts(this, None);
        assert_eq!(
            (&shown["rows"], &shown["cursor"]),
            (&Value::Null, &Value::Null)
        );
    });
}

#[gpui::test]
fn without_a_card_nothing_is_told(cx: &mut TestAppContext) {
    let bench = Bench::new("qa-none");
    let (view, cx) = bench.launch(catalog(), cx);
    press(&view, cx, Press::Normal);
    assert_eq!(told(&view, cx), Value::Null);
    // And no host build publishes anything.
    assert!(view.update(cx, |this, _| shown(this, None).is_none()));
}
