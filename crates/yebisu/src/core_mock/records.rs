//! What a test says about the mock core's terminals (`cwd`, `foreground`,
//! `name`, `title`), and every `terminal.run` the mock received, whole.
use super::doc::Store;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(super) struct Records {
    fields: BTreeMap<String, Map<String, Value>>,
    runs: Vec<(String, Value)>,
    missing: BTreeSet<String>,
    ended: BTreeSet<String>,
    refused: Option<(&'static str, String)>,
}

impl Records {
    /// Whether `terminal.run` with these params names a folder that is gone.
    pub(super) fn folder_missing(&self, params: &Value) -> bool {
        params["cwd"]
            .as_str()
            .is_some_and(|cwd| self.missing.contains(cwd))
    }

    /// Why `terminal.run` with these params is refused: every run is, or its
    /// name is another terminal's.
    pub(super) fn refusal(&self, params: &Value) -> Option<(&'static str, String)> {
        let taken = params["name"].as_str().filter(|name| {
            let named = |fields: &Map<String, Value>| fields.get("name") == Some(&params["name"]);
            !name.is_empty() && self.fields.values().any(named)
        });
        let taken = taken.map(|name| ("name_taken", format!("the name {name} is taken")));
        self.refused.clone().or(taken)
    }

    /// Whether `terminal.attach` with these params comes after the end.
    pub(super) fn ended(&self, params: &Value) -> bool {
        params["terminal"]
            .as_str()
            .is_some_and(|address| self.ended.contains(address))
    }
}

impl Store {
    /// `address` is listed with `fields` over the mock's own from now on.
    pub(crate) fn describe(&self, address: &str, fields: Value) {
        let Value::Object(fields) = fields else {
            panic!("fields of {address}: {fields}");
        };
        self.lock()
            .records
            .fields
            .entry(address.to_owned())
            .or_default()
            .extend(fields);
    }

    /// `terminal.run` in `folder` is refused from now on.
    pub(crate) fn lose_folder(&self, folder: &str) {
        self.lock().records.missing.insert(folder.to_owned());
    }

    /// Every `terminal.run` is refused with `message` from now on; `None`
    /// starts terminals again.
    pub(crate) fn refuse_runs(&self, message: Option<&str>) {
        self.lock().records.refused = message.map(|text| ("spawn_failed", text.to_owned()));
    }

    /// `address` has always ended by the time it is attached.
    pub(crate) fn end_before_attach(&self, address: &str) {
        self.lock().records.ended.insert(address.to_owned());
    }

    /// The params of every `terminal.run` that started a terminal, in order.
    pub(crate) fn runs(&self) -> Vec<Value> {
        let state = self.lock();
        let runs = state.records.runs.iter();
        runs.map(|(_, params)| params.clone()).collect()
    }

    /// The address and `keep` of each of those runs, in the same order.
    pub(crate) fn run_keeps(&self) -> Vec<(String, bool)> {
        let state = self.lock();
        let runs = state.records.runs.iter();
        runs.map(|(address, params)| (address.clone(), params["keep"] == true))
            .collect()
    }

    /// Keeps a `terminal.run`; its terminal is listed in the asked folder.
    pub(super) fn record_run(&self, address: &str, params: &Value) {
        let run = (address.to_owned(), params.clone());
        self.lock().records.runs.push(run);
        if params["cwd"].is_string() {
            self.describe(address, serde_json::json!({"cwd": params["cwd"]}));
        }
    }

    /// Writes what `describe` said about `address` over `record`.
    pub(super) fn dress(&self, address: &str, record: &mut Value) {
        if let Some(fields) = self.lock().records.fields.get(address) {
            for (key, value) in fields {
                record[key.as_str()] = value.clone();
            }
        }
    }
}
