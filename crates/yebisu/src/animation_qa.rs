//! Simulator QA: name the Core Animation animations that keep XCTest from going idle.
//!
//! XCTest waits for the app's animations to finish before every query and gives up
//! after 60 s ("App animations complete notification not received"). One P9 smoke run
//! sat in that wait until the CI job timed out, so the animation's owner was never
//! recorded. While the P9 QA build runs, `sample` is called once a second from the UI
//! thread and writes one `animations-running` record into the observation file when an
//! animation has stayed on any layer of any window for `STUCK_AFTER`: each layer's
//! window, owning view and animations. When that stretch ends it writes
//! `animations-ended` with how long it lasted, so a record without one means the
//! animation never stopped on its own while the process ran.
#[cfg(any(test, all(target_os = "ios", target_abi = "sim")))]
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// XCTest's own idle waits take 3 s to 11 s in a healthy run; past this the app is stuck.
pub(crate) const STUCK_AFTER: Duration = Duration::from_secs(10);
/// One record per stuck stretch, and never more than this many per process.
const MAX_RECORDS: usize = 8;

/// What one sample means for the record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Event {
    /// Nothing to write.
    Quiet,
    /// Animations have run for `STUCK_AFTER`: write `animations-running`.
    Stuck,
    /// A stretch that was written ended after this long: write `animations-ended`.
    Ended(Duration),
}

pub(crate) struct Watch {
    since: Option<Instant>,
    recorded: bool,
    records: usize,
}

impl Watch {
    pub(crate) const fn new() -> Self {
        Self {
            since: None,
            recorded: false,
            records: 0,
        }
    }

    /// Feeds one sample. Returns `Stuck` exactly once for each continuous stretch in
    /// which animations were running for at least `STUCK_AFTER`, and `Ended` with the
    /// stretch's length at the first sample without running animations after it; a
    /// stretch that was not recorded ends quietly.
    pub(crate) fn observe(&mut self, now: Instant, running: bool) -> Event {
        if !running {
            let ended = match (self.recorded, self.since) {
                (true, Some(since)) => Event::Ended(now.saturating_duration_since(since)),
                _ => Event::Quiet,
            };
            self.since = None;
            self.recorded = false;
            return ended;
        }
        let since = *self.since.get_or_insert(now);
        if self.recorded
            || self.records >= MAX_RECORDS
            || now.saturating_duration_since(since) < STUCK_AFTER
        {
            return Event::Quiet;
        }
        self.recorded = true;
        self.records += 1;
        Event::Stuck
    }
}

/// Consecutive sampled identities, bounded so a diagnostic cannot flood the sink.
#[cfg(any(test, all(target_os = "ios", target_abi = "sim")))]
#[derive(Default)]
struct Transitions {
    active: BTreeMap<String, serde_json::Value>,
    interval: BTreeMap<String, (serde_json::Value, usize, usize)>,
    interval_overflow: bool,
    records: usize,
    capped: bool,
}

#[cfg(any(test, all(target_os = "ios", target_abi = "sim")))]
impl Transitions {
    fn observe(&mut self, layers: &[serde_json::Value]) -> Vec<serde_json::Value> {
        let mut next = BTreeMap::new();
        for layer in layers {
            let Some(id) = layer["layer_id"].as_str() else {
                continue;
            };
            let Some(keys) = layer["keys"].as_array() else {
                continue;
            };
            for key in keys {
                let Some(key) = key.as_str() else { continue };
                let animation = layer["animations"]
                    .as_array()
                    .and_then(|items| items.iter().find(|item| item["key"] == key));
                let animation_id = animation.and_then(|item| item["animation_id"].as_str());
                next.insert(format!("{id}:{key}:{animation_id:?}"), serde_json::json!({
                    "layer_id": id, "view_id": layer["view_id"], "view": layer["view"],
                    "window": layer["window"], "class": layer["class"], "key": key, "details": animation,
                }));
            }
        }
        let mut events = Vec::new();
        for (id, value) in &next {
            if !self.active.contains_key(id) {
                events
                    .push(serde_json::json!({"kind":"animation-sample-start", "animation":value}));
            }
        }
        for (id, value) in &self.active {
            if !next.contains_key(id) {
                events.push(serde_json::json!({"kind":"animation-sample-end", "animation":value}));
            }
        }
        self.active = next;
        for event in &events {
            let value = &event["animation"];
            let Some(id) = value["layer_id"].as_str() else {
                continue;
            };
            if self.interval.len() >= 32 && !self.interval.contains_key(id) {
                self.interval_overflow = true;
                continue;
            }
            let entry = self.interval.entry(id.to_owned()).or_insert_with(|| (serde_json::json!({
                "layer_id":id, "view_id":value["view_id"], "view":value["view"], "window":value["window"]
            }), 0, 0));
            if event["kind"] == "animation-sample-start" {
                entry.1 += 1;
            } else {
                entry.2 += 1;
            }
        }
        let remaining = 256usize.saturating_sub(self.records);
        if events.len() > remaining {
            events.truncate(remaining);
            if !self.capped {
                events.push(serde_json::json!({"kind":"animation-samples-capped"}));
                self.capped = true;
            }
        }
        self.records += events.len().min(remaining);
        events
    }

    fn take_summary(&mut self) -> Vec<serde_json::Value> {
        let mut result: Vec<_> = std::mem::take(&mut self.interval).into_values().map(|(identity, starts, ends)|
            serde_json::json!({"identity": identity, "starts": starts, "ends": ends})).collect();
        if std::mem::take(&mut self.interval_overflow) {
            result.push(serde_json::json!({"other_layers_omitted": true}));
        }
        result
    }

    fn rearm(&mut self) {
        self.records = 0;
        self.capped = false;
    }
}

#[cfg(all(target_os = "ios", target_abi = "sim"))]
mod native {
    use super::{Event, STUCK_AFTER, Transitions, Watch};
    use crate::observation::Observation;
    use objc2::{class, msg_send, rc::Retained, runtime::AnyObject};
    use objc2_foundation::{NSArray, NSString};
    use std::{sync::Mutex, time::Instant};

    static WATCH: Mutex<Watch> = Mutex::new(Watch::new());
    static TRANSITIONS: Mutex<Option<(Instant, Transitions, u64, bool)>> = Mutex::new(None);
    const MAX_DEPTH: usize = 24;
    const MAX_LAYERS: usize = 32;

    /// Call from the UI thread. Does nothing outside the P9 QA build.
    pub(crate) fn sample(observation: &Observation) {
        if std::env::var_os("YEBISU_CORE_QA").is_none() {
            return;
        }
        let layers = running_animations(false);
        let Ok(mut watch) = WATCH.lock() else {
            return;
        };
        match watch.observe(Instant::now(), !layers.is_empty()) {
            Event::Quiet => {}
            Event::Stuck => observation.record(serde_json::json!({
                "kind": "animations-running",
                "after_seconds": STUCK_AFTER.as_secs(),
                "layers": layers,
            })),
            Event::Ended(lasted) => observation.record(serde_json::json!({
                "kind": "animations-ended",
                "seconds": lasted.as_secs_f64(),
            })),
        }
    }

    /// The opt-in palette probe samples at most ten times a second.
    pub(crate) fn sample_transitions(observation: &Observation, palette_open: bool) {
        if std::env::var_os("YEBISU_PALETTE_ANIMATION_QA").is_none() {
            return;
        }
        let Ok(mut state) = TRANSITIONS.lock() else {
            return;
        };
        let now = Instant::now();
        let (last, watch, samples, was_open) = state.get_or_insert_with(|| {
            (
                now - std::time::Duration::from_millis(100),
                Transitions::default(),
                0,
                false,
            )
        });
        if now.duration_since(*last) < std::time::Duration::from_millis(100) {
            return;
        }
        *last = now;
        *samples += 1;
        if *was_open && !palette_open {
            watch.rearm();
            observation.record_without_waiting(
                serde_json::json!({"kind":"animation-sampler-rearmed", "samples":*samples}),
            );
        }
        *was_open = palette_open;
        let events = watch.observe(&running_animations(true));
        if *samples == 1 || *samples % 100 == 0 {
            let summary = watch.take_summary();
            observation.record_without_waiting(serde_json::json!({"kind":"animation-sampler-heartbeat", "samples":*samples, "interval_ms":100, "layers":summary, "active":watch.active.len(), "detail_capped":watch.capped}));
        }
        for event in events {
            observation.record_without_waiting(event);
        }
    }

    // The class name of an object, or "nil".
    #[allow(
        unsafe_code,
        reason = "Simulator QA reads the class of a UIKit object on the main thread"
    )]
    fn class_name(object: *mut AnyObject) -> String {
        // SAFETY: a non-null Objective-C object pointer returned by UIKit.
        unsafe { object.as_ref() }.map_or_else(
            || "nil".to_owned(),
            |object| object.class().name().to_string_lossy().into_owned(),
        )
    }

    // Layers that carry at least one animation: their window, owning view (the layer's
    // delegate), class, animation keys, and each animation's class, duration and repeat
    // count (an infinite repeat count, or a duration far past STUCK_AFTER, is a loop).
    #[allow(
        unsafe_code,
        reason = "Simulator QA reads public CALayer properties on the main thread"
    )]
    fn running_animations(include_ids: bool) -> Vec<serde_json::Value> {
        // SAFETY: public CALayer methods with their declared signatures, called on the main thread.
        unsafe fn walk(
            window: &str,
            layer: &AnyObject,
            depth: usize,
            include_ids: bool,
            found: &mut Vec<serde_json::Value>,
        ) {
            unsafe {
                let keys: Option<Retained<NSArray<NSString>>> = msg_send![layer, animationKeys];
                if let Some(keys) = keys
                    && keys.count() > 0
                    && found.len() < MAX_LAYERS
                {
                    let mut animations = Vec::new();
                    for key in keys.iter() {
                        let animation: *mut AnyObject = msg_send![layer, animationForKey: &*key];
                        let Some(animation) = animation.as_ref() else {
                            continue;
                        };
                        let duration: f64 = msg_send![animation, duration];
                        let repeat: f32 = msg_send![animation, repeatCount];
                        let mut record = serde_json::json!({
                            "key": key.to_string(),
                            "class": animation.class().name().to_string_lossy(),
                            "duration": duration,
                            "repeat_count": if repeat.is_finite() { serde_json::json!(repeat) } else { serde_json::json!("inf") },
                        });
                        if include_ids {
                            record["animation_id"] = format!("{animation:p}").into();
                        }
                        animations.push(record);
                    }
                    let delegate: *mut AnyObject = msg_send![layer, delegate];
                    let mut record = serde_json::json!({
                        "window": window,
                        "view": class_name(delegate),
                        "class": layer.class().name().to_string_lossy(),
                        "keys": keys.iter().map(|key| key.to_string()).collect::<Vec<_>>(),
                        "animations": animations,
                    });
                    if include_ids {
                        record["layer_id"] = format!("{layer:p}").into();
                        record["view_id"] = format!("{delegate:p}").into();
                    }
                    found.push(record);
                }
                if depth >= MAX_DEPTH {
                    return;
                }
                let children: Option<Retained<NSArray<AnyObject>>> = msg_send![layer, sublayers];
                if let Some(children) = children {
                    for child in children.iter() {
                        walk(window, &child, depth + 1, include_ids, found);
                    }
                }
            }
        }
        let mut found = Vec::new();
        // SAFETY: public UIKit methods with their declared signatures, called from a UI callback.
        unsafe {
            let app: *mut AnyObject = msg_send![class!(UIApplication), sharedApplication];
            let windows: Retained<NSArray<AnyObject>> = msg_send![app, windows];
            for window in windows.iter() {
                let name = window.class().name().to_string_lossy().into_owned();
                let layer: Retained<AnyObject> = msg_send![&*window, layer];
                walk(&name, &layer, 0, include_ids, &mut found);
            }
        }
        found
    }
}

#[cfg(all(target_os = "ios", target_abi = "sim"))]
pub(crate) use native::{sample, sample_transitions};

#[cfg(test)]
mod tests;
