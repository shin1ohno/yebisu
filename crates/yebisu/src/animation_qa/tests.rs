use super::{
    Counts, Event, FlagWatch, IDLE_WINDOW, IdleProbe, STILL_ON_AFTER, STUCK_AFTER, Transitions,
    Watch,
};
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

fn counts(frames: u64, renders: u64) -> Counts {
    Counts { frames, renders }
}

#[test]
fn idle_probe_reports_each_second_after_a_close_only() {
    let start = Instant::now();
    let mut probe = IdleProbe::default();
    assert!(
        probe.poll(start, counts(0, 0), true).is_none(),
        "no close yet"
    );
    probe.close(start, counts(10, 4));
    let half = start + Duration::from_millis(500);
    assert!(probe.poll(half, counts(40, 5), true).is_none());
    let record = probe
        .poll(after(start, 1), counts(70, 6), false)
        .unwrap_or_default();
    assert_eq!(record["kind"], "idle-probe");
    assert_eq!(record["close"], 1);
    assert_eq!(record["frames"], 60);
    assert_eq!(record["renders"], 2);
    assert_eq!(record["polls"], 2);
    assert_eq!(record["animating_polls"], 1);
    // The next second counts from the record just written.
    let next = probe.poll(after(start, 2), counts(70, 6), false);
    assert_eq!(
        next.as_ref().map(|record| record["frames"].clone()),
        Some(0.into())
    );
    // Past the window nothing more is written until the next close.
    let late = start + IDLE_WINDOW + Duration::from_secs(1);
    assert!(probe.poll(late, counts(90, 9), false).is_none());
    probe.close(late, counts(90, 9));
    let again = probe.poll(late + Duration::from_secs(1), counts(91, 9), false);
    assert_eq!(
        again.as_ref().map(|record| record["close"].clone()),
        Some(2.into())
    );
    assert_eq!(again.map(|record| record["frames"].clone()), Some(1.into()));
}

#[test]
fn flag_watch_records_changes_and_a_flag_that_stays_on() {
    let start = Instant::now();
    let mut watch = FlagWatch::new();
    assert_eq!(
        watch.observe(start, Some(false)),
        Some(true),
        "first sample is a change"
    );
    assert_eq!(watch.observe(start, Some(false)), None);
    assert_eq!(
        watch.observe(start, Some(true)),
        Some(true),
        "the flag rose"
    );
    let mut still_on = 0;
    for tenth in 1..=300 {
        let now = start + Duration::from_millis(100 * tenth);
        if watch.observe(now, Some(true)) == Some(false) {
            still_on += 1;
        }
    }
    assert_eq!(
        still_on,
        STILL_ON_AFTER.len(),
        "one still-on record per step while it stays on"
    );
    assert_eq!(
        watch.observe(after(start, 31), Some(false)),
        Some(true),
        "the flag cleared"
    );
    assert_eq!(watch.observe(after(start, 32), Some(false)), None);
}
