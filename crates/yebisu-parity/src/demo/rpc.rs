//! The calls that need no channel, and the answers herdr-core gives.
use super::{DemoHerd, MACHINE, Record, Start};
use crate::Error;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// The protocol generation the demo speaks.
pub(super) const GENERATION: u64 = 1;
/// The herdr-core version whose answers these are.
const VERSION: &str = "0.1.13";
/// The demo core's permanent id.
const CORE_ID: &str = "de300000000000000000000000000001";

/// Every method the demo answers.
// keep-sorted start
const METHODS: [&str; 11] = [
    "doc.get",
    "doc.set",
    "events.subscribe",
    "hello",
    "terminal.attach",
    "terminal.get",
    "terminal.kill",
    "terminal.label",
    "terminal.list",
    "terminal.put",
    "terminal.run",
];
// keep-sorted end

/// Why a call was refused: a word for programs and one for people.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Refusal {
    kind: &'static str,
    message: String,
}

impl Refusal {
    pub(super) fn new(kind: &'static str, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    /// The JSON-RPC error object.
    pub(super) fn to_json(&self) -> Value {
        json!({"code": -32000, "message": self.message, "data": {"kind": self.kind}})
    }
}

impl From<Error> for Refusal {
    fn from(error: Error) -> Self {
        let kind = match error {
            Error::Conflict(_) => "conflict",
            Error::Missing("machine") => "machine_unknown",
            Error::Missing(_) => "not_found",
            Error::NotReady(_) => "finished",
            Error::Full(_) => "unavailable",
            _ => "invalid_params",
        };
        Self::new(kind, error.to_string())
    }
}

pub(super) type Answer = Result<Value, Refusal>;

/// The parameters of a call. A wrong type is refused, never guessed.
pub(super) struct Params<'a>(&'a Value);

impl<'a> Params<'a> {
    pub(super) fn new(request: &'a Value) -> Self {
        Self(&request["params"])
    }

    fn read<T>(
        &self,
        name: &str,
        read: impl FnOnce(&'a Value) -> Option<T>,
    ) -> Result<Option<T>, Refusal> {
        match self.0.get(name) {
            None | Some(Value::Null) => Ok(None),
            Some(value) => read(value).map(Some).ok_or_else(|| wrong(name)),
        }
    }

    fn text(&self, name: &str) -> Result<&'a str, Refusal> {
        self.read(name, Value::as_str)?.ok_or_else(|| wrong(name))
    }

    pub(super) fn terminal(&self) -> Result<&'a str, Refusal> {
        self.text("terminal")
    }

    pub(super) fn flag(&self, name: &str) -> Result<bool, Refusal> {
        Ok(self.read(name, Value::as_bool)?.unwrap_or(false))
    }

    /// A number that is zero when it is not given.
    pub(super) fn number<T: TryFrom<u64> + Default>(&self, name: &str) -> Result<T, Refusal> {
        let read = |value: &Value| T::try_from(value.as_u64()?).ok();
        Ok(self.read(name, read)?.unwrap_or_default())
    }

    fn owned(&self, name: &str) -> Result<Option<String>, Refusal> {
        Ok(self.read(name, Value::as_str)?.map(str::to_owned))
    }

    fn labels(&self) -> Result<BTreeMap<String, String>, Refusal> {
        let read = |labels: &Map<String, Value>| {
            let label =
                |(name, value): (&String, &Value)| Some((name.clone(), value.as_str()?.to_owned()));
            labels.iter().map(label).collect::<Option<BTreeMap<_, _>>>()
        };
        let labels = self.read("labels", |value| read(value.as_object()?))?;
        Ok(labels.unwrap_or_default())
    }
}

fn wrong(name: &str) -> Refusal {
    Refusal::new("invalid_params", format!("{name} is missing or wrong"))
}

/// The answer to the handshake.
pub(super) fn hello() -> Value {
    json!({
        "core": {"id": CORE_ID, "name": MACHINE},
        "features": [],
        "framed": true,
        "generation": GENERATION,
        "methods": METHODS,
        "version": VERSION,
    })
}

/// The records of the terminals, only live ones unless `all`.
pub(super) fn records(herd: &DemoHerd, all: bool) -> Vec<Value> {
    let listed = herd.terminals().filter(|record| all || record.live());
    listed.map(Record::to_json).collect()
}

/// Answers `method`, for every method that opens no channel.
pub(super) fn call(herd: &mut DemoHerd, method: &str, params: &Params<'_>) -> Answer {
    match method {
        "doc.get" => {
            let (value, version) = herd.document(params.text("name")?);
            Ok(json!({"value": value, "version": version}))
        }
        "doc.set" => {
            let value = params.0.get("value").cloned().unwrap_or_default();
            let version = params.number("version")?;
            let version = herd.set_document(params.text("name")?, value, version)?;
            Ok(json!({"version": version}))
        }
        "hello" => Ok(hello()),
        "terminal.get" => record(herd, params.terminal()?),
        "terminal.kill" => {
            herd.kill(params.terminal()?)?;
            record(herd, params.terminal()?)
        }
        "terminal.label" => {
            herd.label(params.terminal()?, &params.labels()?)?;
            record(herd, params.terminal()?)
        }
        "terminal.list" => {
            let all = params.flag("all")?;
            let ended = herd.terminals().filter(|record| !record.live()).count();
            let hidden = if all { 0 } else { ended };
            Ok(json!({"terminals": records(herd, all), "hidden_finished": hidden}))
        }
        "terminal.put" => {
            let bytes = decoded(params.text("data")?).ok_or_else(|| wrong("data"))?;
            let path = herd.put(params.terminal()?, params.text("name")?, bytes)?;
            Ok(json!({"path": path, "bytes": bytes}))
        }
        "terminal.run" => {
            let words = |value: &Value| {
                let words = value.as_array()?.iter();
                words.map(|word| Some(word.as_str()?.to_owned())).collect()
            };
            let address = herd.run(Start {
                argv: params.read("argv", words)?.unwrap_or_default(),
                cwd: params.owned("cwd")?,
                keep: params.flag("keep")?,
                labels: params.labels()?,
                name: params.owned("name")?,
                on: params.owned("on")?,
            })?;
            record(herd, &address)
        }
        _ => Err(Refusal::new(
            "unknown_method",
            "the demo has no such method",
        )),
    }
}

fn record(herd: &DemoHerd, address: &str) -> Answer {
    Ok(herd.terminal(address)?.to_json())
}

/// How many bytes padded base64 `text` holds. The demo needs no more: what a
/// person sends is not kept.
fn decoded(text: &str) -> Option<usize> {
    let body = text.trim_end_matches('=');
    let padding = text.len() - body.len();
    let known = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/');
    let whole = text.len().is_multiple_of(4) && padding <= 2 && body.bytes().all(known);
    whole.then(|| text.len() / 4 * 3 - padding)
}
