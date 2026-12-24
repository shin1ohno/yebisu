//! herdr-core's documents: named JSON values that clients share, each with a
//! version that a write must name. The official app keeps its spaces and tabs
//! in one of them, so a Herdr 2 host without it would look unlike any other.
use serde_json::{Value, json};
use std::collections::BTreeMap;

const APP: &str = "herdr-app";
/// herdr-core refuses larger values.
const MAX_BYTES: usize = 1 << 20;

pub(super) struct Docs(BTreeMap<String, (Value, u64)>);

impl Docs {
    /// The official app's document with one space and a tab for each of
    /// `terminals`.
    pub(super) fn new(terminals: &[&str]) -> Self {
        let tabs: Vec<Value> = terminals
            .iter()
            .enumerate()
            .map(|(index, terminal)| {
                // The official app's ids: a kind and 32 hex digits.
                let tab = format!("tb{:032x}", index + 1);
                let block = format!("p{:032x}", index + 1);
                json!({"id": tab, "name": terminal, "root": {
                "id": tab, "type": "row", "children": [
                    {"id": block, "type": "block", "content": {"terminal": terminal}}
                ]}})
            })
            .collect();
        let space = json!({"id": format!("sp{:032x}", 1), "name": "練習",
            "folder": "/practice", "tabs": tabs});
        let value = json!({"spaces": [space]});
        Self(BTreeMap::from([(APP.to_owned(), (value, 1))]))
    }

    pub(super) fn get(&self, name: &str) -> Value {
        let (value, version) = self.0.get(name).cloned().unwrap_or_default();
        json!({"value": value, "version": version})
    }

    /// Writes over `version` and returns the new one, or the refusal's kind.
    pub(super) fn set(
        &mut self,
        name: &str,
        value: &Value,
        version: u64,
    ) -> Result<u64, &'static str> {
        if value.to_string().len() > MAX_BYTES {
            return Err("invalid_params");
        }
        let current = self.0.get(name).map_or(0, |(_, version)| *version);
        if version != current {
            return Err("conflict");
        }
        self.0.insert(name.to_owned(), (value.clone(), version + 1));
        Ok(version + 1)
    }
}
