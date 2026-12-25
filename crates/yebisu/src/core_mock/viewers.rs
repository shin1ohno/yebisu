//! Who looks at each terminal of the private core peer: every attach, resize
//! and detach it received, and (once a test asks for it) the size each
//! terminal has, which its active viewers set and another client can set too.
// The Simulator build compiles this peer but only the tests read the record.
#![cfg_attr(not(test), allow(dead_code))]
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

/// One `terminal.attach` and the channel it got. Channels are numbered per
/// connection; `connection` tells two of them apart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Attached {
    pub(crate) connection: u64,
    pub(crate) channel: u32,
    pub(crate) terminal: String,
    pub(crate) observe: bool,
    pub(crate) size: (u16, u16),
    pub(crate) history: u64,
}

#[derive(Default)]
struct State {
    connections: u64,
    attaches: Vec<Attached>,
    /// The channel and the size of every RESIZE frame.
    resizes: Vec<(u32, (u16, u16))>,
    detached: BTreeSet<u32>,
    /// The terminal and the cell size of every FACTS frame.
    cells: Vec<(String, Value)>,
    refuse_observers: bool,
    /// The size of each terminal; `None` while every one stays 80 x 24.
    sizes: Option<BTreeMap<String, (u16, u16)>>,
    /// More fields of a terminal's record, such as its parent.
    records: BTreeMap<String, Value>,
    /// What the program of a terminal asked for: part of every first paint.
    modes: BTreeMap<String, String>,
    /// The core's id, unless it is the one every peer has.
    core: Option<String>,
    /// How long after its reply an attach gets its first paint.
    paint_after: Duration,
}

/// Shared by every connection of a [`super::Host`].
#[derive(Clone, Default)]
pub(crate) struct Viewers(Arc<Mutex<State>>);

impl Viewers {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// This host's core gets an id of its own: what the app remembers of a
    /// terminal over all connections is then this test's alone.
    pub(crate) fn alone(&self) {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let next = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.lock().core = Some(format!("alone-{next}"));
    }

    pub(super) fn core(&self, usual: &str) -> String {
        self.lock().core.clone().unwrap_or(usual.into())
    }

    pub(super) fn connect(&self) -> u64 {
        let mut state = self.lock();
        state.connections += 1;
        state.connections
    }

    /// The refusal of an attach, if the test asked for one.
    pub(super) fn refusal(&self, params: &Value) -> Option<Value> {
        (self.lock().refuse_observers && params["observe"] == json!(true))
            .then(|| json!({"code": -32000, "message": "not now", "data": {"kind": "busy"}}))
    }

    pub(super) fn attach(&self, connection: u64, channel: u32, params: &Value) {
        let mut state = self.lock();
        let side = |key: &str| {
            params[key]
                .as_u64()
                .and_then(|side| u16::try_from(side).ok())
                .unwrap_or_default()
        };
        let attached = Attached {
            connection,
            channel,
            terminal: params["terminal"].as_str().unwrap_or_default().to_owned(),
            observe: params["observe"] == json!(true),
            size: (side("cols"), side("rows")),
            history: params["history"].as_u64().unwrap_or_default(),
        };
        if !attached.observe
            && let Some(sizes) = &mut state.sizes
        {
            sizes.insert(attached.terminal.clone(), attached.size);
        }
        state.attaches.push(attached);
    }

    pub(super) fn resize(&self, connection: u64, channel: u32, payload: &[u8]) {
        let &[a, b, c, d] = payload else {
            return;
        };
        let size = (u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d]));
        let mut state = self.lock();
        state.resizes.push((channel, size));
        let viewer = state
            .attaches
            .iter()
            .rev()
            .find(|attached| attached.connection == connection && attached.channel == channel)
            .filter(|attached| !attached.observe)
            .map(|attached| attached.terminal.clone());
        if let (Some(terminal), Some(sizes)) = (viewer, &mut state.sizes) {
            sizes.insert(terminal, size);
        }
    }

    /// Whether `channel` only looks: its size is nobody's.
    pub(super) fn observes(&self, connection: u64, channel: u32) -> bool {
        self.lock()
            .attaches
            .iter()
            .rev()
            .find(|attached| attached.connection == connection && attached.channel == channel)
            .is_some_and(|attached| attached.observe)
    }

    pub(super) fn facts(&self, terminal: &str, payload: &[u8]) {
        if let Ok(facts) = serde_json::from_slice::<Value>(payload) {
            let cell = facts["cell"].clone();
            self.lock().cells.push((terminal.to_owned(), cell));
        }
    }

    /// The cell sizes viewers told, with their terminals, oldest first.
    pub(crate) fn cells(&self) -> Vec<(String, Value)> {
        self.lock().cells.clone()
    }

    pub(super) fn detach(&self, channel: u32) {
        self.lock().detached.insert(channel);
    }

    /// Adds what the test gave this terminal to its `record`.
    pub(super) fn describe_into(&self, address: &str, record: &mut Value) {
        let state = self.lock();
        if let Some(sizes) = &state.sizes {
            let (cols, rows) = sizes.get(address).copied().unwrap_or((80, 24));
            record["cols"] = json!(cols);
            record["rows"] = json!(rows);
        }
        if let Some(more) = state.records.get(address).and_then(Value::as_object) {
            for (key, value) in more {
                record[key.as_str()] = value.clone();
            }
        }
    }

    /// Whether an attach reply reports the terminal's own size.
    pub(super) fn tracks_sizes(&self) -> bool {
        self.lock().sizes.is_some()
    }

    /// Waits as long as a test wants between an attach's reply and its paint.
    pub(super) fn wait_to_paint(&self) {
        let after = self.lock().paint_after;
        std::thread::sleep(after);
    }

    /// From now on the first paint of an attach comes `after` its reply, as
    /// over a slow line.
    pub(crate) fn paint_after(&self, after: Duration) {
        self.lock().paint_after = after;
    }

    pub(super) fn modes(&self, terminal: &str) -> String {
        self.lock().modes.get(terminal).cloned().unwrap_or_default()
    }

    /// The program of `terminal` asked for `modes` (escape sequences), which
    /// every attach from now on paints first.
    pub(crate) fn set_modes(&self, terminal: &str, modes: &str) {
        self.lock()
            .modes
            .insert(terminal.to_owned(), modes.to_owned());
    }

    pub(crate) fn attaches(&self) -> Vec<Attached> {
        self.lock().attaches.clone()
    }

    pub(crate) fn resizes(&self) -> Vec<(u32, (u16, u16))> {
        self.lock().resizes.clone()
    }

    pub(crate) fn detached(&self, channel: u32) -> bool {
        self.lock().detached.contains(&channel)
    }

    pub(crate) fn refuse_observers(&self, refuse: bool) {
        self.lock().refuse_observers = refuse;
    }

    /// Another client is at `terminal` and gives it this size. From the first
    /// call on, every terminal keeps the size its viewers give it.
    pub(crate) fn size_elsewhere(&self, terminal: &str, size: (u16, u16)) {
        self.lock()
            .sizes
            .get_or_insert_default()
            .insert(terminal.to_owned(), size);
    }

    pub(crate) fn size(&self, terminal: &str) -> Option<(u16, u16)> {
        self.lock().sizes.as_ref()?.get(terminal).copied()
    }

    /// `fields` join the record every list gives for `terminal`.
    pub(crate) fn describe(&self, terminal: &str, fields: Value) {
        self.lock().records.insert(terminal.to_owned(), fields);
    }
}
