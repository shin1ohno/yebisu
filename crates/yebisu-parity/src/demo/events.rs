//! What changed, for subscribers: the newest changes only, each with its
//! number. A subscriber that is too far behind reads everything again.
use super::record::Record;
use serde_json::{Value, json};
use std::collections::VecDeque;

/// How many changes are kept.
const MAX_EVENTS: usize = 256;

#[derive(Clone, Debug, Default)]
pub(super) struct Events {
    seq: u64,
    lines: VecDeque<String>,
}

impl Events {
    /// The number of the newest change.
    pub(super) fn seq(&self) -> u64 {
        self.seq
    }

    fn push(&mut self, params: Value) {
        self.seq += 1;
        let mut params = params;
        params["seq"] = json!(self.seq);
        let line = json!({"jsonrpc": "2.0", "method": "event", "params": params});
        if self.lines.len() == MAX_EVENTS {
            self.lines.pop_front();
        }
        self.lines.push_back(line.to_string());
    }

    /// Something happened to `terminal`.
    pub(super) fn terminal(&mut self, terminal: &str, kind: &str, data: Value) {
        self.push(json!({"type": kind, "terminal": terminal, "data": data}));
    }

    /// Document `name` has a new `version`.
    pub(super) fn document(&mut self, name: &str, version: u64) {
        self.push(json!({"type": "doc", "data": {"name": name, "version": version}}));
    }

    /// Every difference between two records of one terminal. A turn's end is
    /// told after its status, as herdr-core does.
    pub(super) fn difference(&mut self, before: &Record, now: &Record) {
        let address = now.address.as_str();
        if (before.cols, before.rows) != (now.cols, now.rows) {
            let size = json!({"cols": now.cols, "rows": now.rows});
            self.terminal(address, "size", size);
        }
        if before.live() && !now.live() {
            let ended = json!({"exit_code": now.exit_code, "finished_ms": now.finished_ms,
                "reason": now.reason, "signal": null});
            self.terminal(address, "finished", ended);
            return;
        }
        if before.foreground != now.foreground {
            self.terminal(address, "foreground", now.foreground_json());
        }
        if before.title != now.title {
            self.terminal(address, "title", json!({"title": now.title}));
        }
        if before.status != now.status {
            let status = json!({"status": now.status_json(), "status_ms": now.status_ms,
                "reported": now.status.is_some()});
            self.terminal(address, "status", status);
        }
        if before.turn != now.turn {
            let state = now.status.as_ref().map(|status| status.state.as_str());
            self.terminal(address, "turn", json!({"turn": now.turn, "state": state}));
        }
        if before.labels != now.labels {
            let labels = json!({"labels": now.labels, "record": now.to_json()});
            self.terminal(address, "labels", labels);
        }
    }

    /// The changes after `seen`, or none when some of them are gone.
    pub(super) fn after(&self, seen: u64) -> Option<impl Iterator<Item = &str>> {
        let missing = self.seq.checked_sub(seen)?;
        let skip = self.lines.len() as u64;
        let skip = skip.checked_sub(missing)?;
        let skip = usize::try_from(skip).ok()?;
        Some(self.lines.iter().skip(skip).map(String::as_str))
    }
}
