use super::{Event, STUCK_AFTER, Transitions, Watch};
use std::time::{Duration, Instant};

fn after(start: Instant, seconds: u64) -> Instant {
    start + Duration::from_secs(seconds)
}

#[test]
fn transition_samples_report_each_layer_key_start_and_end() {
    let mut watch = Transitions::default();
    let first = serde_json::json!({"layer_id":"one", "view":"Keyboard", "view_id":"view1", "keys":["fade", "move"]});
    let second = serde_json::json!({"layer_id":"two", "view":"Keyboard", "view_id":"view2", "keys":["fade"]});
    let started = watch.observe(&[first.clone(), second.clone()]);
    assert_eq!(started.len(), 3);
    assert!(
        started
            .iter()
            .all(|event| event["kind"] == "animation-sample-start")
    );
    assert!(watch.observe(&[first.clone(), second]).is_empty());
    let ended = watch.observe(&[first]);
    assert_eq!(ended.len(), 1);
    assert_eq!(ended[0]["kind"], "animation-sample-end");
    assert_eq!(ended[0]["animation"]["view_id"], "view2");
    assert_eq!(watch.observe(&[]).len(), 2);
}

#[test]
fn transition_samples_report_cap_once() {
    let mut watch = Transitions::default();
    let keys: Vec<_> = (0..300).map(|i| format!("key{i}")).collect();
    let layer = serde_json::json!({"layer_id":"one", "keys":keys});
    let events = watch.observe(&[layer]);
    assert_eq!(events.len(), 257);
    assert_eq!(events[256]["kind"], "animation-samples-capped");
    assert!(watch.observe(&[]).is_empty());
    let summary = watch.take_summary();
    assert_eq!(summary[0]["starts"], 300);
    assert_eq!(summary[0]["ends"], 300);
    assert!(watch.take_summary().is_empty());
    watch.rearm();
    let next = serde_json::json!({"layer_id":"one", "keys":["next"]});
    let events = watch.observe(&[next]);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["kind"], "animation-sample-start");
}

#[test]
fn replacement_under_the_same_key_is_a_new_sampled_animation() {
    let mut watch = Transitions::default();
    let layer = |id| serde_json::json!({"layer_id":"one", "keys":["fade"], "animations":[{"key":"fade", "animation_id":id}]});
    assert_eq!(watch.observe(&[layer("old")]).len(), 1);
    let events = watch.observe(&[layer("new")]);
    assert_eq!(events.len(), 2);
    assert!(
        events
            .iter()
            .any(|event| event["kind"] == "animation-sample-start")
    );
    assert!(
        events
            .iter()
            .any(|event| event["kind"] == "animation-sample-end")
    );
}

#[test]
fn transition_summary_reports_an_identity_limit() {
    let mut watch = Transitions::default();
    let layers: Vec<_> = (0..33)
        .map(|i| serde_json::json!({"layer_id":format!("{i}"), "keys":["move"]}))
        .collect();
    watch.observe(&layers);
    let summary = watch.take_summary();
    assert_eq!(summary.len(), 33);
    assert_eq!(summary[32]["other_layers_omitted"], true);
}

#[test]
fn records_once_when_animations_outlast_the_threshold() {
    let start = Instant::now();
    let mut watch = Watch::new();
    assert_eq!(watch.observe(start, true), Event::Quiet);
    assert_eq!(
        watch.observe(after(start, STUCK_AFTER.as_secs() - 1), true),
        Event::Quiet
    );
    assert_eq!(
        watch.observe(after(start, STUCK_AFTER.as_secs()), true),
        Event::Stuck
    );
    assert_eq!(
        watch.observe(after(start, STUCK_AFTER.as_secs() + 1), true),
        Event::Quiet
    );
    assert_eq!(watch.observe(after(start, 60), true), Event::Quiet);
}

#[test]
fn short_animations_are_never_recorded() {
    let start = Instant::now();
    let mut watch = Watch::new();
    for second in 0..60 {
        // Each animation lasts 2 s, the usual keyboard transition.
        let running = second % 5 < 2;
        assert_eq!(watch.observe(after(start, second), running), Event::Quiet);
    }
}

#[test]
fn a_gap_without_animations_starts_a_new_stretch() {
    let start = Instant::now();
    let mut watch = Watch::new();
    assert_eq!(watch.observe(start, true), Event::Quiet);
    assert_eq!(watch.observe(after(start, 10), true), Event::Stuck);
    assert_eq!(
        watch.observe(after(start, 11), false),
        Event::Ended(Duration::from_secs(11))
    );
    assert_eq!(watch.observe(after(start, 12), true), Event::Quiet);
    assert_eq!(watch.observe(after(start, 21), true), Event::Quiet);
    assert_eq!(watch.observe(after(start, 22), true), Event::Stuck);
}

#[test]
fn a_process_records_a_bounded_number_of_stretches() {
    let start = Instant::now();
    let mut watch = Watch::new();
    let mut recorded = 0;
    for stretch in 0..20u64 {
        let base = stretch * 100;
        // The gap ends the previous stretch (reported as Ended when it was recorded).
        assert_ne!(watch.observe(after(start, base), false), Event::Stuck);
        for second in 0..=STUCK_AFTER.as_secs() + 1 {
            recorded +=
                usize::from(watch.observe(after(start, base + 1 + second), true) == Event::Stuck);
        }
    }
    assert_eq!(recorded, 8);
}

#[test]
fn a_recorded_stretch_reports_how_long_it_lasted_once() {
    let start = Instant::now();
    let mut watch = Watch::new();
    assert_eq!(watch.observe(start, true), Event::Quiet);
    assert_eq!(watch.observe(after(start, 10), true), Event::Stuck);
    assert_eq!(watch.observe(after(start, 70), true), Event::Quiet);
    assert_eq!(
        watch.observe(after(start, 71), false),
        Event::Ended(Duration::from_secs(71))
    );
    assert_eq!(watch.observe(after(start, 72), false), Event::Quiet);
    // A short stretch that was never recorded ends quietly.
    assert_eq!(watch.observe(after(start, 80), true), Event::Quiet);
    assert_eq!(watch.observe(after(start, 82), false), Event::Quiet);
}
