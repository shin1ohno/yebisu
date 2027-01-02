//! Opt-in server-history fixture of the private core peer. A test turns it on
//! with [`Store::enable`]; until then the peer answers `terminal.attach` with
//! its fixed banner and none of this runs.
//!
//! The fixture keeps, per terminal, the numbered marker lines the program
//! "printed" and retains at most `retain` of them, as a core with a small
//! history budget does. An attach is answered like the real server: the
//! newest `history` rows it still holds (never more than it holds), then the
//! screen, in fragmented DATA frames. Lines printed later are delivered in
//! order behind it. The markers outlive a connection, so a reconnect sees the
//! same terminal.
// The Simulator build compiles this peer but only the tests drive the fixture.
#![cfg_attr(not(test), allow(dead_code))]
use serde_json::Value;
use std::{
    collections::BTreeMap,
    ops::Range,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

/// A first paint and live output are cut into DATA frames of this size.
const FRAGMENT: usize = 4096;

/// What one `terminal.attach` asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Attach {
    pub cols: u64,
    pub history: u64,
    pub observe: bool,
    pub rows: u64,
}

#[derive(Default)]
struct Script {
    attaches: Vec<Attach>,
    /// The sequence number after the newest line.
    end: u64,
    /// The sequence number of the oldest line still held.
    start: u64,
}

#[derive(Default)]
struct State {
    /// Lines to print right behind the next first paint.
    after_attach: u64,
    mailboxes: BTreeMap<u64, Vec<(String, Vec<u8>)>>,
    next_connection: u64,
    /// Lines a terminal holds; `None` while the fixture is off.
    retain: Option<u64>,
    scripts: BTreeMap<String, Script>,
    /// The pause of the link between two frames of a paint.
    pace: std::time::Duration,
    /// Paints as `paint_as_a_core` says.
    real: bool,
    /// Terminals whose attach is answered but never painted.
    silent: Vec<String>,
}

impl State {
    fn print(&mut self, terminal: &str, count: u64) {
        let Some(retain) = self.retain else {
            return;
        };
        let script = self.scripts.entry(terminal.to_owned()).or_default();
        let mut bytes = Vec::new();
        for _ in 0..count {
            if script.end > 0 {
                bytes.extend_from_slice(b"\r\n");
            }
            bytes.extend_from_slice(Store::marker(terminal, script.end).as_bytes());
            script.end += 1;
        }
        script.start = script.start.max(script.end.saturating_sub(retain));
        for mailbox in self.mailboxes.values_mut() {
            mailbox.push((terminal.to_owned(), bytes.clone()));
        }
    }
}

/// Shared by every connection of a [`super::Host`].
#[derive(Clone, Default)]
pub(crate) struct Store {
    state: Arc<Mutex<State>>,
}

impl Store {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The text of line `number` of `terminal`: short, fixed-width and unique.
    pub(crate) fn marker(terminal: &str, number: u64) -> String {
        format!("{terminal}:{number:07}")
    }

    /// Every terminal from now on keeps at most `retain` lines (history and
    /// screen together) and answers an attach from them.
    pub(crate) fn enable(&self, retain: u64) {
        self.lock().retain = Some(retain);
    }

    /// `terminal` prints `count` more numbered lines, to its attached
    /// channels and to every later attach.
    pub(crate) fn print(&self, terminal: &str, count: u64) {
        self.lock().print(terminal, count);
    }

    /// Deliver the captured PTY stream verbatim to the private test peer.
    #[cfg(all(test, unix))]
    pub(crate) fn deliver_fixture(&self, terminal: &str, bytes: &[u8]) {
        for mailbox in self.lock().mailboxes.values_mut() {
            mailbox.push((terminal.to_owned(), bytes.to_vec()));
        }
    }

    /// The next first paint is followed at once by `count` printed lines.
    pub(crate) fn print_behind_next_paint(&self, count: u64) {
        self.lock().after_attach = count;
    }

    /// The frames of a paint arrive this far apart, as over a slow link.
    pub(crate) fn pace(&self, pause: std::time::Duration) {
        self.lock().pace = pause;
    }

    /// Attaches paint as herdr-core 0.1.13 does: the history, a screen of
    /// line feeds that scrolls it out, one more than it takes, and only then
    /// the screen.
    pub(crate) fn paint_as_a_core(&self) {
        self.lock().real = true;
    }

    /// `terminal` never paints from now on, as over a stalled link.
    pub(crate) fn silence(&self, terminal: &str) {
        self.lock().silent.push(terminal.to_owned());
    }

    /// Every attach `terminal` received, oldest first.
    pub(crate) fn attaches(&self, terminal: &str) -> Vec<Attach> {
        self.lock()
            .scripts
            .get(terminal)
            .map(|script| script.attaches.clone())
            .unwrap_or_default()
    }

    /// The line numbers `terminal` still holds.
    pub(crate) fn held(&self, terminal: &str) -> Range<u64> {
        self.lock()
            .scripts
            .get(terminal)
            .map_or(0..0, |script| script.start..script.end)
    }

    /// The connections still open, oldest first.
    pub(crate) fn connections(&self) -> Vec<u64> {
        self.lock().mailboxes.keys().copied().collect()
    }

    /// Delivers `text` as live output of `terminal` on connection `id` only,
    /// as a route that outlives its session would. The terminal's script never
    /// holds it, so no later attach replays it. `false` once `id` is closed.
    pub(crate) fn deliver_to(&self, id: u64, terminal: &str, text: &str) -> bool {
        let mut state = self.lock();
        let Some(mailbox) = state.mailboxes.get_mut(&id) else {
            return false;
        };
        mailbox.push((terminal.to_owned(), text.as_bytes().to_vec()));
        true
    }

    pub(super) fn connect(&self) -> Connection {
        let mut state = self.lock();
        let id = state.next_connection;
        state.next_connection += 1;
        state.mailboxes.insert(id, Vec::new());
        Connection {
            id,
            store: self.clone(),
        }
    }
}

/// One peer thread's view of the [`Store`].
pub(super) struct Connection {
    id: u64,
    store: Store,
}

impl Connection {
    /// Records the attach and returns its first paint as DATA payloads, or
    /// `None` while the fixture is off.
    pub(super) fn attach(&self, terminal: &str, params: &Value) -> Option<Vec<Vec<u8>>> {
        let mut state = self.store.lock();
        state.retain?;
        let record = Attach {
            cols: params["cols"].as_u64().unwrap_or(0),
            history: params["history"].as_u64().unwrap_or(0),
            observe: params["observe"].as_bool().unwrap_or(false),
            rows: params["rows"].as_u64().unwrap_or(0),
        };
        let real = state.real;
        let silent = state.silent.iter().any(|silent| silent == terminal);
        let script = state.scripts.entry(terminal.to_owned()).or_default();
        script.attaches.push(record.clone());
        if silent {
            return Some(Vec::new());
        }
        let held = script.end - script.start;
        let screen = held.min(record.rows);
        let history = (held - screen).min(record.history);
        // Homing the cursor keeps even an empty screen's paint non-empty, as
        // the real server's is: a silent first paint is a failure.
        let mut paint = b"\x1b[H".to_vec();
        let lines = |numbers: Range<u64>| {
            let lines = numbers.map(|number| Store::marker(terminal, number));
            lines.collect::<Vec<_>>().join("\r\n").into_bytes()
        };
        let first = script.end - screen;
        if real {
            paint.extend(b"\x1b[2J");
            paint.extend(lines(first - history..first));
            paint.extend(b"\x1b[0m\r\n");
            paint.extend((0..record.rows).map(|_| b'\n'));
            paint.extend(b"\x1b[H\x1b[2J\x1b[3g\x1b[H");
            paint.extend(lines(first..script.end));
        } else {
            paint.extend(lines(first - history..script.end));
        }
        // What was printed before this paint is in it already.
        if let Some(mailbox) = state.mailboxes.get_mut(&self.id) {
            mailbox.retain(|(name, _)| name != terminal);
        }
        let behind = std::mem::take(&mut state.after_attach);
        state.print(terminal, behind);
        // Over a slow link the last rows are a frame of their own.
        let end = if state.pace.is_zero() {
            paint.len()
        } else {
            paint.len().saturating_sub(128)
        };
        let (most, last) = paint.split_at(end);
        let pieces = most.chunks(FRAGMENT).chain(last.chunks(FRAGMENT));
        Some(pieces.map(<[u8]>::to_vec).collect())
    }

    pub(super) fn pause(&self) -> std::time::Duration {
        self.store.lock().pace
    }

    /// The live output printed since the last call, as (terminal, DATA).
    pub(super) fn drain(&self) -> Vec<(String, Vec<u8>)> {
        let mut state = self.store.lock();
        let Some(mailbox) = state.mailboxes.get_mut(&self.id) else {
            return Vec::new();
        };
        std::mem::take(mailbox)
            .into_iter()
            .flat_map(|(terminal, bytes)| {
                bytes
                    .chunks(FRAGMENT)
                    .map(|piece| (terminal.clone(), piece.to_vec()))
                    .collect::<Vec<_>>()
            })
            .collect()
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.store.lock().mailboxes.remove(&self.id);
    }
}
