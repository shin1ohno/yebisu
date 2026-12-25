//! What a subscribed connection of the private core peer hears of the
//! terminals: like herdr-core it says each change once, when it happens.
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The records as the connection knows them.
#[derive(Default)]
pub(super) struct Told(BTreeMap<String, Value>);

impl Told {
    /// What a list said, or nothing before the first subscription.
    pub(super) fn listed(records: impl Iterator<Item = Value>) -> Self {
        let named = |record: Value| Some((record["address"].as_str()?.to_owned(), record));
        Self(records.filter_map(named).collect())
    }

    /// The event lines that lead to `now`. The start and the status of an
    /// `unheard` terminal are said by events of their own, or lost.
    pub(super) fn step(&mut self, now: Self, unheard: impl Fn(&str) -> bool) -> Vec<Vec<u8>> {
        let mut lines = Vec::new();
        let mut say = |address: &str, kind: &str, data: Value| {
            let line = json!({"jsonrpc": "2.0", "method": "event", "params":
                {"seq": 0, "type": kind, "terminal": address, "data": data}});
            lines.push(format!("{line}\n").into_bytes());
        };
        for address in self.0.keys().filter(|known| !now.0.contains_key(*known)) {
            say(address, "removed", json!({}));
        }
        for (address, record) in &now.0 {
            let Some(before) = self.0.get(address) else {
                if !unheard(address) {
                    say(address, "created", record.clone());
                }
                continue;
            };
            let changed = |field: &str| before[field] != record[field];
            if changed("cols") || changed("rows") {
                let size = json!({"cols": record["cols"], "rows": record["rows"]});
                say(address, "size", size);
            }
            if changed("foreground") {
                say(address, "foreground", record["foreground"].clone());
            }
            if changed("title") {
                say(address, "title", json!({"title": record["title"]}));
            }
            if changed("status") && !unheard(address) {
                let status = json!({"reported": true, "status": record["status"]});
                say(address, "status", status);
            }
            if ["cwd", "labels", "name", "parent", "pid"]
                .into_iter()
                .any(changed)
            {
                let labels = json!({"labels": record["labels"], "record": record});
                say(address, "labels", labels);
            }
        }
        *self = now;
        lines
    }
}
