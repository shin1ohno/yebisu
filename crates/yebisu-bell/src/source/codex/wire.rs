//! The JSON-RPC of the app server, as far as this client speaks it. Codex
//! leaves out the `jsonrpc` member, and so does this.

use super::{
    Error, Result,
    frames::{Frame, Reader, Writer},
};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::{sync::mpsc, task::spawn_blocking};

/// Messages between the reader and the owner of a connection. When it is full,
/// the reader waits and the server keeps what follows.
const QUEUE: usize = 256;
/// Larger messages are not parsed on a thread that others need.
const LARGE: usize = 64 * 1024;
const MAX_ID: usize = 256;

/// The name of a server's request, exactly as it came. Numbers and strings are
/// different names.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct Id(String);

impl Id {
    pub(super) fn new(value: &Value) -> Option<Self> {
        let usable = match value {
            Value::Number(number) => number.is_i64() || number.is_u64(),
            Value::String(name) => name.len() <= MAX_ID,
            _ => false,
        };
        usable.then(|| Self(value.to_string()))
    }
}

#[derive(Debug)]
pub(super) enum Incoming {
    /// The server wants an answer. One this program does not give must not
    /// get any reply: an error, too, would close the prompt at the terminal.
    Request {
        id: Id,
        method: String,
        params: Value,
    },
    Notice {
        method: String,
        params: Value,
    },
    /// To a call of this client; `None` when the server refused it.
    Reply {
        call: u64,
        result: Option<Value>,
    },
    Ping(Vec<u8>),
}

#[derive(Deserialize)]
struct Raw {
    #[serde(default)]
    id: Option<Value>,
    #[serde(default)]
    method: Option<String>,
    #[serde(default)]
    params: Value,
    #[serde(default)]
    result: Option<Value>,
}

/// `None` for what is no message of this protocol.
pub(super) fn parse(bytes: &[u8]) -> Option<Incoming> {
    let raw: Raw = serde_json::from_slice(bytes).ok()?;
    Some(match (raw.id, raw.method) {
        (Some(id), Some(method)) => Incoming::Request {
            id: Id::new(&id)?,
            method,
            params: raw.params,
        },
        (None, Some(method)) => Incoming::Notice {
            method,
            params: raw.params,
        },
        (Some(id), None) => Incoming::Reply {
            call: id.as_u64()?,
            result: raw.result,
        },
        (None, None) => return None,
    })
}

/// Starts the task that only reads. It ends with the connection, or when nobody
/// takes its messages any more.
pub(super) fn read(mut reader: Reader) -> mpsc::Receiver<Incoming> {
    let (messages, receiver) = mpsc::channel(QUEUE);
    tokio::spawn(async move {
        while let Ok(frame) = reader.next().await {
            let message = match frame {
                Frame::Message(bytes) if bytes.len() > LARGE => {
                    spawn_blocking(move || parse(&bytes)).await.ok().flatten()
                }
                Frame::Message(bytes) => parse(&bytes),
                // Whatever it was about is then unknown, and shown as such.
                Frame::TooLarge => None,
                Frame::Ping(payload) => Some(Incoming::Ping(payload)),
            };
            if let Some(message) = message
                && messages.send(message).await.is_err()
            {
                return;
            }
        }
    });
    receiver
}

impl Writer {
    pub(super) async fn call(&mut self, id: u64, method: &str, params: Value) -> Result<()> {
        self.json(&json!({ "id": id, "method": method, "params": params }))
            .await
    }

    pub(super) async fn notify(&mut self, method: &str) -> Result<()> {
        self.json(&json!({ "method": method })).await
    }

    /// Answers one request of the server. The only way this client does so.
    pub(super) async fn answer(&mut self, id: &Id, result: &Value) -> Result<()> {
        let id: Value =
            serde_json::from_str(&id.0).map_err(|_| Error::Protocol("an unusable name"))?;
        self.json(&json!({ "id": id, "result": result })).await
    }

    async fn json(&mut self, message: &Value) -> Result<()> {
        self.message(message.to_string().as_bytes()).await
    }
}

#[cfg(test)]
#[path = "wire_tests.rs"]
mod tests;
