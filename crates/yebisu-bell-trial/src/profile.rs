//! Everything the contract leaves open and this runner had to assume, in one
//! place that a JSON file can change. The README lists each assumption.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{Error, Result};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Profile {
    /// Command lines after the program's path.
    pub serve: Vec<String>,
    pub pair: Vec<String>,
    /// `{device}` is replaced by the device identifier.
    pub revoke: Vec<String>,
    pub hook: Vec<String>,
    /// Extra environment of every process that is started.
    pub env: BTreeMap<String, String>,
    /// Content of `apns/config.json`; `{key_id}`, `{team_id}`, `{topic}`.
    pub apns_config: Value,
    /// Body of `PUT /v1/push`; `{token}`.
    pub push_body: Value,
    /// Body of `POST /v1/session/challenge`; `{device}`.
    pub challenge_body: Value,
    /// Fields under the session signature, in order: `hub`, `device`,
    /// `challenge` (the decoded bytes) or `challenge_text`.
    pub session_signed: Vec<String>,
    /// Body of `POST /v1/session`; `{device}`, `{challenge}`, `{signature}`.
    pub session_body: Value,
    /// Names of fields in the hub's replies.
    pub challenge_field: String,
    pub token_field: String,
    pub claim_field: String,
    pub digits_field: String,
    pub topic: String,
    /// Name of a setting under `[trial]` that gives a question's lifetime in
    /// milliseconds. Without it a schedule with expiry takes over a minute.
    pub lifetime_key: Option<String>,
    /// Demand a `resumed` line after the agent reported a finished tool.
    pub expect_resumed: bool,
    pub ready_ms: u64,
    /// How long a question may take to become visible.
    pub visible_ms: u64,
    /// How long the program may take to notice something at the terminal.
    pub settle_ms: u64,
    /// How long one call may take.
    pub call_ms: u64,
}

impl Default for Profile {
    fn default() -> Self {
        let words = |list: &[&str]| list.iter().map(|word| (*word).to_owned()).collect();
        Self {
            serve: words(&["serve"]),
            pair: words(&["pair", "--json"]),
            revoke: words(&["revoke", "{device}"]),
            hook: words(&["hook", "claude"]),
            env: BTreeMap::new(),
            apns_config: json!({
                "key_id": "{key_id}", "team_id": "{team_id}", "topic": "{topic}"
            }),
            push_body: json!({ "v": 1, "environment": "production", "alert": "{token}" }),
            challenge_body: json!({ "v": 1, "device": "{device}" }),
            session_signed: words(&["hub", "device", "challenge"]),
            session_body: json!({
                "v": 1, "device": "{device}", "challenge": "{challenge}",
                "signature": "{signature}"
            }),
            challenge_field: "challenge".to_owned(),
            token_field: "token".to_owned(),
            claim_field: "claim".to_owned(),
            digits_field: "digits".to_owned(),
            topic: "com.shin1ohno.yebisu.phone".to_owned(),
            lifetime_key: None,
            expect_resumed: true,
            ready_ms: 10_000,
            visible_ms: 5_000,
            settle_ms: 3_000,
            call_ms: 10_000,
        }
    }
}

impl Profile {
    pub fn read(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path).map_err(|source| Error::File {
            action: "read",
            path: path.to_owned(),
            source,
        })?;
        serde_json::from_str(&text).map_err(|error| Error::Usage(format!("profile: {error}")))
    }

    /// The lifetime the program will really use for a wanted one.
    pub fn lifetime_ms(&self, wanted: u64) -> u64 {
        if self.lifetime_key.is_some() {
            wanted
        } else {
            wanted.div_ceil(60_000).max(1) * 60_000
        }
    }
}

/// Replaces `{name}` in every string of a JSON value.
pub fn fill(value: &Value, names: &[(&str, &str)]) -> Value {
    match value {
        Value::String(text) => Value::String(fill_text(text, names)),
        Value::Array(items) => items.iter().map(|item| fill(item, names)).collect(),
        Value::Object(fields) => fields
            .iter()
            .map(|(key, item)| (key.clone(), fill(item, names)))
            .collect(),
        other => other.clone(),
    }
}

pub fn fill_text(text: &str, names: &[(&str, &str)]) -> String {
    names.iter().fold(text.to_owned(), |text, (name, value)| {
        text.replace(&format!("{{{name}}}"), value)
    })
}
