//! The mock core's documents (issue #144): `doc.get`, `doc.set` with the
//! version check of herdr-core, `doc` events for every subscribed
//! connection, and the labels `terminal.run` was given.
//!
//! The store belongs to the mock `Host`, so it outlives one connection like
//! herdr-core's documents do. Tests change it from outside (another app's
//! write, with or without an event) and read every `doc.set` it received.
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

/// herdr-core refuses larger values with `invalid_params`.
const MAX_VALUE: usize = 1_048_576;
/// The longest a held `doc.set` waits (`hold_sets`): a test that never
/// releases it still ends.
const HOLD_LIMIT: Duration = Duration::from_secs(10);
/// The document the official app keeps its layout in.
#[cfg(any(test, all(target_os = "ios", target_abi = "sim")))]
const APP: &str = "herdr-app";

enum Event {
    Doc {
        name: String,
        version: u64,
    },
    #[cfg(test)]
    Missed,
}

#[derive(Default)]
struct State {
    /// Each name's value and version; a name never written is absent.
    docs: BTreeMap<String, (Value, u64)>,
    /// Every `doc.set` received, accepted or not: its value and version.
    sets: Vec<(Value, u64)>,
    /// The document each of `sets` was for.
    #[cfg(test)]
    set_names: Vec<String>,
    /// The core's id, when a test gave it another than the usual one.
    #[cfg(test)]
    core_id: Option<String>,
    /// `doc.set`s still to lose: not applied and never answered.
    #[cfg(test)]
    lost_sets: usize,
    /// `doc.set`s still to find that another app wrote just before them.
    conflicts: usize,
    /// The other app's writes so far: the value of its `"external"` key.
    external: u64,
    events: Vec<Event>,
    labels: BTreeMap<String, Value>,
    /// The status a terminal reports, by address (`set_status`).
    statuses: BTreeMap<String, Value>,
    /// Finished terminals and why, listed with `terminal.list {all: true}`.
    finished: BTreeMap<String, String>,
    /// `terminal.list`s still to fail.
    list_failures: usize,
    /// `doc.set`s wait unanswered until `release_sets` (`hold_sets`).
    held: bool,
    /// `doc.set`s waiting now.
    waiting: usize,
    #[cfg(test)]
    doc_get_held: bool,
    #[cfg(test)]
    doc_get_claimed: bool,
    #[cfg(test)]
    doc_get_deadline: Option<std::time::Instant>,
    #[cfg(test)]
    doc_get_waiting: usize,
    #[cfg(test)]
    doc_get_released: usize,
    #[cfg(test)]
    methods: Vec<String>,
    #[cfg(test)]
    attachments: Vec<String>,
    /// How `terminal.get` answers for an address, in place of the default.
    get_answers: BTreeMap<String, Get>,
    /// Every `terminal.get` received: its address.
    #[cfg(test)]
    gets: Vec<String>,
}

/// How the mock core answers `terminal.get` for one address, in place of
/// the default: the live terminal, the finished one, or `not_found`.
// Only tests choose an answer; the Simulator QA mode keeps the default.
#[cfg_attr(not(test), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Get {
    /// A live terminal, though `terminal.list` leaves it out.
    Live,
    /// A refusal of this kind.
    Fail(&'static str),
    /// No answer at all: the client's call times out.
    Silent,
}

/// One host's documents, shared by every connection to it.
#[derive(Clone, Default)]
pub(crate) struct Store(Arc<(Mutex<State>, Condvar)>);

impl Store {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits while `hold_sets` holds the writes, at most `HOLD_LIMIT`.
    fn wait_held(&self) {
        let mut state = self.lock();
        state.waiting += 1;
        let (mut state, _) = self
            .0
            .1
            .wait_timeout_while(state, HOLD_LIMIT, |state| state.held)
            .unwrap_or_else(PoisonError::into_inner);
        state.waiting -= 1;
    }

    /// The store a Simulator QA run starts with: `YEBISU_CORE_DOC_QA`
    /// names a fixture of `fixtures/herdr-app/`, and
    /// `YEBISU_CORE_DOC_QA_CONFLICTS=<n>` makes the first `n` writes find
    /// that another app wrote first (`conflict_next`).
    pub(crate) fn qa() -> Self {
        #[cfg(all(target_os = "ios", target_abi = "sim"))]
        if let Some(value) = std::env::var("YEBISU_CORE_DOC_QA")
            .ok()
            .and_then(|name| qa_fixture(&name))
        {
            let store = Self::default();
            store.write(APP, value, false);
            let conflicts = std::env::var("YEBISU_CORE_DOC_QA_CONFLICTS").ok();
            store.conflict_next(conflicts.and_then(|n| n.parse().ok()).unwrap_or(0));
            return store;
        }
        Self::default()
    }

    /// The answer to a document method, or `None` for any other method.
    /// `Err` is the JSON-RPC error object.
    pub(crate) fn call(&self, method: &str, params: &Value) -> Option<Result<Value, Value>> {
        #[cfg(test)]
        {
            let mut state = self.lock();
            state.methods.push(method.to_owned());
            if method == "terminal.attach" {
                state
                    .attachments
                    .push(params["terminal"].as_str().unwrap_or_default().to_owned());
            }
        }
        let name = params["name"].as_str().unwrap_or_default().to_owned();
        match method {
            "doc.get" => {
                let state = self.lock();
                let (value, version) = state.docs.get(&name).cloned().unwrap_or_default();
                Some(Ok(json!({"value": value, "version": version})))
            }
            "doc.set" => {
                let value = params["value"].clone();
                let version = params["version"].as_u64().unwrap_or_default();
                let bytes = serde_json::to_vec(&value).map_or(usize::MAX, |bytes| bytes.len());
                let answer = self.set(&name, value, version, bytes);
                #[cfg(all(target_os = "ios", target_abi = "sim"))]
                record(
                    &json!({"method": "doc.set", "name": name, "version": version,
                    "bytes": bytes, "result": answer.as_ref().map_or_else(
                        |error| error["data"]["kind"].clone(), |_| json!("ok"))}),
                );
                Some(answer)
            }
            "terminal.list" => {
                let mut state = self.lock();
                (state.list_failures > 0).then(|| {
                    state.list_failures -= 1;
                    Err(refusal("unavailable", "the list failed"))
                })
            }
            _ => None,
        }
    }

    #[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
    pub(crate) fn set_qa_doc(&self, value: Value) {
        self.write(APP, value, false);
    }

    /// The terminals `herdr-app` names, in the document's order.
    pub(crate) fn named_terminals(&self) -> Vec<String> {
        fn walk(value: &Value, out: &mut Vec<String>) {
            match value {
                Value::Object(map) => {
                    if let Some(Value::String(address)) = map.get("terminal") {
                        out.push(address.clone());
                    }
                    map.values().for_each(|child| walk(child, out));
                }
                Value::Array(items) => items.iter().for_each(|child| walk(child, out)),
                _ => {}
            }
        }
        let mut found = Vec::new();
        if let Some((value, _)) = self.lock().docs.get(APP) {
            walk(value, &mut found);
        }
        found
    }

    /// The finished terminals `terminal.list {all: true}` adds.
    pub(crate) fn finished(&self) -> Vec<Value> {
        let state = self.lock();
        state
            .finished
            .iter()
            .map(|(address, reason)| {
                json!({"address": address, "state": "finished", "reason": reason})
            })
            .collect()
    }

    fn set(&self, name: &str, value: Value, version: u64, bytes: usize) -> Result<Value, Value> {
        self.wait_held();
        self.external(name);
        let mut state = self.lock();
        #[cfg(test)]
        state.set_names.push(name.to_owned());
        state.sets.push((value.clone(), version));
        if bytes > MAX_VALUE {
            return Err(refusal("invalid_params", "the value is larger than 1 MiB"));
        }
        let current = state.docs.get(name).map_or(0, |(_, version)| *version);
        if version != current {
            return Err(refusal("conflict", "the document changed"));
        }
        drop(state);
        Ok(json!({"version": self.write(name, value, true)}))
    }

    /// Stores `value` over the current version; returns the new version.
    fn write(&self, name: &str, value: Value, event: bool) -> u64 {
        let mut state = self.lock();
        let version = state.docs.get(name).map_or(0, |(_, version)| *version) + 1;
        state.docs.insert(name.to_owned(), (value, version));
        if event {
            state.events.push(Event::Doc {
                name: name.to_owned(),
                version,
            });
        }
        version
    }

    /// The next `count` `doc.set`s find that another app wrote first: it
    /// sets a top-level `"external"` key, so each is refused as stale.
    pub(crate) fn conflict_next(&self, count: usize) {
        self.lock().conflicts = count;
    }

    /// The other app's write before a `doc.set`, while `conflict_next` lasts.
    fn external(&self, name: &str) {
        let mut state = self.lock();
        if state.conflicts == 0 {
            return;
        }
        state.conflicts -= 1;
        state.external += 1;
        let external = state.external;
        let (mut value, _) = state.docs.get(name).cloned().unwrap_or_default();
        drop(state);
        if !value.is_object() {
            value = json!({});
        }
        value["external"] = json!(external);
        self.write(name, value, true);
    }

    /// Events so far; a new subscription hears only the later ones.
    pub(crate) fn event_count(&self) -> usize {
        self.lock().events.len()
    }

    /// The event lines after `seen`, which moves past them.
    pub(crate) fn events_after(&self, seen: &mut usize) -> Vec<Vec<u8>> {
        let state = self.lock();
        let lines = state
            .events
            .iter()
            .enumerate()
            .skip(*seen)
            .map(|(index, event)| {
                let seq = index + 1;
                let line = match event {
                    Event::Doc { name, version } => json!({"jsonrpc": "2.0", "method": "event",
                    "params": {"seq": seq, "type": "doc",
                        "data": {"name": name, "version": version}}}),
                    #[cfg(test)]
                    Event::Missed => json!({"jsonrpc": "2.0", "method": "missed",
                    "params": {"seq": seq, "terminals": []}}),
                };
                format!("{line}\n").into_bytes()
            });
        let lines: Vec<_> = lines.collect();
        *seen = state.events.len();
        lines
    }

    /// Keeps the labels a `terminal.run` asked for.
    /// A `terminal.run` with labels also leaves a receipt for p9-check
    /// (#144 D4: a new document tab's terminal carries the official app's
    /// `herdr.space`, `herdr.tab` and `herdr.seen`).
    pub(crate) fn record_labels(&self, address: &str, labels: &Value) {
        if labels.is_object() {
            self.lock()
                .labels
                .insert(address.to_owned(), labels.clone());
            #[cfg(all(target_os = "ios", target_abi = "sim"))]
            record(&json!({"method": "terminal.run", "terminal": address, "labels": labels}));
        }
    }

    /// A terminal's labels as `terminal.list` reports them.
    pub(crate) fn labels(&self, address: &str) -> Value {
        self.lock()
            .labels
            .get(address)
            .cloned()
            .unwrap_or_else(|| json!({}))
    }

    /// The answer to `terminal.get` for `address`, or `None` for no answer.
    /// `live` is the terminal's record when it is live; otherwise a
    /// finished terminal is its finished record and any other is
    /// `not_found`, as herdr-core answers.
    pub(crate) fn get(&self, address: &str, live: Option<Value>) -> Option<Result<Value, Value>> {
        let finished = self
            .finished()
            .into_iter()
            .find(|terminal| terminal["address"] == address);
        #[cfg(test)]
        self.lock().gets.push(address.to_owned());
        let answer = self.lock().get_answers.get(address).copied();
        match answer {
            Some(Get::Silent) => None,
            Some(Get::Fail(kind)) => Some(Err(refusal(kind, "the get failed"))),
            Some(Get::Live) => Some(Ok(json!({"address": address, "labels": {},
                "argv": ["sh"], "cwd": "/tmp", "state": "live", "created_ms": 1,
                "screen": "", "cols": 80, "rows": 24}))),
            None => Some(
                live.or(finished)
                    .ok_or_else(|| refusal("not_found", &format!("no terminal {address}"))),
            ),
        }
    }
}

/// Another program at the documents: the tests, and the answer deck's QA
/// night (`shell/deck/qa.rs`).
impl Store {
    /// Another program writes document `name`, with its event.
    pub(crate) fn set_named(&self, name: &str, value: Value) -> u64 {
        self.write(name, value, true)
    }

    /// A write to `name` whose event never arrives.
    pub(crate) fn set_named_silent(&self, name: &str, value: Value) -> u64 {
        self.write(name, value, false)
    }

    /// The terminal `address` reports `status` from now on.
    pub(crate) fn set_status(&self, address: &str, status: Value) {
        self.lock().statuses.insert(address.to_owned(), status);
    }

    /// What `set_status` gave the terminal `address`.
    pub(crate) fn status(&self, address: &str) -> Option<Value> {
        self.lock().statuses.get(address).cloned()
    }

    /// Document `name` now: its value and version.
    pub(crate) fn named(&self, name: &str) -> (Value, u64) {
        self.lock().docs.get(name).cloned().unwrap_or_default()
    }
}

/// Test hooks: other apps, lost events, and what the mock received.
#[cfg(test)]
impl Store {
    pub(crate) fn defer_doc_get(&self) -> bool {
        let mut state = self.lock();
        if !state.doc_get_held || state.doc_get_claimed {
            return false;
        }
        state.doc_get_claimed = true;
        state.doc_get_waiting += 1;
        state.doc_get_deadline = Some(std::time::Instant::now() + Duration::from_secs(15));
        state.methods.push("doc.get".into());
        self.0.1.notify_all();
        true
    }

    pub(crate) fn deferred_doc_get_ready(&self) -> bool {
        let state = self.lock();
        let timed_out = state
            .doc_get_deadline
            .is_some_and(|deadline| std::time::Instant::now() >= deadline);
        if state.doc_get_held && !timed_out {
            return false;
        }
        true
    }

    pub(crate) fn finish_deferred_doc_get(&self) {
        let mut state = self.lock();
        state.doc_get_waiting = state.doc_get_waiting.saturating_sub(1);
        state.doc_get_deadline = None;
        self.0.1.notify_all();
    }

    pub(crate) fn wait_for_doc_get_release(&self) -> bool {
        let state = self.lock();
        let (state, _) = self
            .0
            .1
            .wait_timeout_while(state, HOLD_LIMIT, |state| state.doc_get_released == 0)
            .unwrap_or_else(PoisonError::into_inner);
        state.doc_get_released > 0
    }

    pub(crate) fn attachments(&self) -> Vec<String> {
        self.lock().attachments.clone()
    }

    pub(crate) fn methods(&self) -> Vec<String> {
        self.lock().methods.clone()
    }

    pub(crate) fn hold_doc_get(&self) {
        let mut state = self.lock();
        state.doc_get_held = true;
        state.doc_get_claimed = false;
        state.doc_get_released = 0;
    }
    pub(crate) fn release_doc_get(&self) {
        let mut state = self.lock();
        state.doc_get_held = false;
        state.doc_get_released += 1;
        self.0.1.notify_all();
    }
    pub(crate) fn wait_for_doc_get(&self) -> bool {
        let state = self.lock();
        let (state, _) = self
            .0
            .1
            .wait_timeout_while(state, HOLD_LIMIT, |state| state.doc_get_waiting == 0)
            .unwrap_or_else(PoisonError::into_inner);
        state.doc_get_waiting != 0
    }

    /// Another app writes `herdr-app`, with its event.
    pub(crate) fn set_external(&self, value: Value) -> u64 {
        self.write(APP, value, true)
    }

    /// A write whose event never arrives (a stream that dropped it).
    pub(crate) fn set_silent(&self, value: Value) -> u64 {
        self.write(APP, value, false)
    }

    /// The subscribed connections hear that events were dropped.
    pub(crate) fn missed(&self) {
        self.lock().events.push(Event::Missed);
    }

    /// `herdr-app` now: its value and version.
    pub(crate) fn doc(&self) -> (Value, u64) {
        self.lock().docs.get(APP).cloned().unwrap_or_default()
    }

    /// Every `doc.set` received, in order.
    pub(crate) fn sets(&self) -> Vec<(Value, u64)> {
        self.lock().sets.clone()
    }

    /// Document `name` says something else under the version it had, as in a
    /// core whose state was wiped and written again.
    pub(crate) fn swap_named(&self, name: &str, value: Value) {
        if let Some((held, _)) = self.lock().docs.get_mut(name) {
            *held = value;
        }
    }

    /// Every `doc.set` received for `name`: its value and version.
    pub(crate) fn sets_named(&self, name: &str) -> Vec<(Value, u64)> {
        let state = self.lock();
        let sets = state.set_names.iter().zip(&state.sets);
        sets.filter(|(set, _)| *set == name)
            .map(|(_, set)| set.clone())
            .collect()
    }

    /// The core answers hello with `id` from now on.
    pub(crate) fn set_core_id(&self, id: &str) {
        self.lock().core_id = Some(id.to_owned());
    }

    pub(crate) fn core_id(&self) -> String {
        self.lock().core_id.clone().unwrap_or("c0ffee".into())
    }

    /// The next `count` `doc.set`s are lost on the way: neither applied nor
    /// answered.
    pub(crate) fn lose_sets(&self, count: usize) {
        self.lock().lost_sets = count;
    }

    /// How many of them are still to come.
    pub(crate) fn sets_to_lose(&self) -> usize {
        self.lock().lost_sets
    }

    /// Whether this `doc.set` is one of those.
    pub(crate) fn loses_set(&self) -> bool {
        let mut state = self.lock();
        let loses = state.lost_sets > 0;
        state.lost_sets = state.lost_sets.saturating_sub(1);
        loses
    }

    /// `address` is listed as finished for `reason` from now on.
    pub(crate) fn finish(&self, address: &str, reason: &str) {
        self.lock()
            .finished
            .insert(address.to_owned(), reason.to_owned());
    }

    /// The next `count` `terminal.list`s fail.
    pub(crate) fn fail_lists(&self, count: usize) {
        self.lock().list_failures = count;
    }

    /// From now on a `doc.set` gets no answer, and is not applied, until
    /// `release_sets`: a write herdr-core is still taking (#210).
    pub(crate) fn hold_sets(&self) {
        self.lock().held = true;
    }

    /// The held `doc.set`s are taken, and later ones at once.
    pub(crate) fn release_sets(&self) {
        self.lock().held = false;
        self.0.1.notify_all();
    }

    /// `doc.set`s waiting for `release_sets` now.
    pub(crate) fn waiting_sets(&self) -> usize {
        self.lock().waiting
    }

    /// `terminal.get` for `address` answers as `answer` from now on;
    /// `None` is the default answer again.
    pub(crate) fn answer_get(&self, address: &str, answer: Option<Get>) {
        let mut state = self.lock();
        match answer {
            Some(answer) => state.get_answers.insert(address.to_owned(), answer),
            None => state.get_answers.remove(address),
        };
    }

    /// Every `terminal.get` received, in order.
    pub(crate) fn gets(&self) -> Vec<String> {
        self.lock().gets.clone()
    }
}

fn refusal(kind: &str, message: &str) -> Value {
    json!({"code": -32000, "message": message, "data": {"kind": kind}})
}

/// The fixtures a Simulator QA run can start from.
#[cfg(all(target_os = "ios", target_abi = "sim"))]
fn qa_fixture(name: &str) -> Option<Value> {
    let text = match name {
        "tree-three-panes" => include_str!("../../fixtures/herdr-app/tree-three-panes.json"),
        "two-spaces" => include_str!("../../fixtures/herdr-app/two-spaces.json"),
        "unknown-fields" => include_str!("../../fixtures/herdr-app/unknown-fields.json"),
        "unreadable-root" => include_str!("../../fixtures/herdr-app/unreadable-root.json"),
        _ => return None,
    };
    serde_json::from_str(text).ok()
}

/// A `doc.set` receipt for p9-check, beside the `terminal.put` ones.
#[cfg(all(target_os = "ios", target_abi = "sim"))]
fn record(receipt: &Value) {
    if let Some(home) = std::env::var_os("HOME") {
        let path = std::path::PathBuf::from(home).join("Documents/p9-core-wire.jsonl");
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = crate::observation::write_jsonl_line(&mut file, receipt);
        }
    }
}

#[cfg(test)]
pub(crate) mod startup_probe {
    use std::{
        collections::BTreeMap,
        sync::{Arc, Condvar, Mutex, OnceLock, PoisonError},
        time::Duration,
    };
    #[derive(Default)]
    struct State {
        entered: bool,
        released: bool,
    }
    pub(crate) struct Gate {
        state: Mutex<State>,
        changed: Condvar,
        hold: bool,
    }
    type Registry = Mutex<BTreeMap<(String, &'static str), Arc<Gate>>>;
    fn registry() -> &'static Registry {
        static REGISTRY: OnceLock<Registry> = OnceLock::new();
        REGISTRY.get_or_init(Default::default)
    }
    pub(crate) fn install(host: &str, phase: &'static str, hold: bool) -> Arc<Gate> {
        let gate = Arc::new(Gate {
            state: Mutex::new(State::default()),
            changed: Condvar::new(),
            hold,
        });
        registry()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert((host.to_owned(), phase), gate.clone());
        gate
    }
    pub(crate) fn remove(host: &str, phase: &'static str) {
        registry()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&(host.to_owned(), phase));
    }
    pub(crate) fn pause(host: &str, phase: &'static str) {
        let gate = registry()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&(host.to_owned(), phase))
            .cloned();
        if let Some(gate) = gate {
            let mut state = gate.state.lock().unwrap_or_else(PoisonError::into_inner);
            state.entered = true;
            gate.changed.notify_all();
            if gate.hold {
                drop(
                    gate.changed
                        .wait_timeout_while(state, Duration::from_secs(10), |s| !s.released)
                        .unwrap_or_else(PoisonError::into_inner),
                );
            }
        }
    }
    impl Gate {
        pub(crate) fn wait(&self) -> bool {
            let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            let (state, _) = self
                .changed
                .wait_timeout_while(state, Duration::from_secs(5), |s| !s.entered)
                .unwrap_or_else(PoisonError::into_inner);
            state.entered
        }
        pub(crate) fn entered(&self) -> bool {
            self.state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .entered
        }
        pub(crate) fn release(&self) {
            self.state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .released = true;
            self.changed.notify_all();
        }
    }
}
