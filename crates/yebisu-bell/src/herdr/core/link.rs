//! Calls to herdr-core in its plain mode: one JSON-RPC message per line.

use super::wire::{Hello, Notice};
use crate::herdr::{Error, Result, boot, error::Code, lines::Lines};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::{path::Path, time::Duration};
use tokio::{io::AsyncWriteExt as _, net::UnixStream};

/// The protocol generation this program speaks.
pub(super) const GENERATION: u32 = 1;
/// herdr-core holds typed keys back for up to three seconds after a person
/// typed in a viewer, so its answers may take that long.
const TIMEOUT: Duration = Duration::from_secs(8);
const MAX_ANSWER: usize = 4 * 1024 * 1024;

/// One run of a herdr-core server.
#[derive(Clone, Copy, Debug)]
pub struct Link<'a> {
    pub socket: &'a Path,
    pub pid: i32,
}

impl Link<'_> {
    pub(super) async fn connect(&self) -> Result<UnixStream> {
        let stream = boot::connect(self.socket).await?;
        if boot::peer(&stream)? != self.pid {
            return Err(Error::Replaced);
        }
        Ok(stream)
    }

    async fn open(&self, method: &str, params: &Value) -> Result<Lines<UnixStream>> {
        let mut stream = self.connect().await?;
        stream.write_all(&request(method, params)).await?;
        Ok(Lines::new(stream, MAX_ANSWER))
    }

    /// One call on its own connection.
    pub async fn call<T: DeserializeOwned>(&self, method: &str, params: Value) -> Result<T> {
        let exchange = async {
            let mut lines = self.open(method, &params).await?;
            answer(&lines.next().await?.ok_or(Error::Closed)?)
        };
        tokio::time::timeout(TIMEOUT, exchange)
            .await
            .map_err(|_| Error::Timeout)?
    }

    pub async fn hello(&self) -> Result<Hello> {
        let hello: Hello = self
            .call("hello", json!({"generation": GENERATION}))
            .await?;
        if hello.generation != GENERATION || hello.core.id.is_empty() {
            return Err(Error::Unsupported);
        }
        Ok(hello)
    }

    /// Follows every terminal.
    pub(super) async fn subscribe(&self) -> Result<Notices> {
        let start = async {
            let mut lines = self.open("events.subscribe", &json!({})).await?;
            answer::<Value>(&lines.next().await?.ok_or(Error::Closed)?)?;
            Ok(Notices(lines))
        };
        tokio::time::timeout(TIMEOUT, start)
            .await
            .map_err(|_| Error::Timeout)?
    }
}

/// An open subscription.
pub(super) struct Notices(Lines<UnixStream>);

impl Notices {
    /// The next notification. May be dropped while it waits.
    pub(super) async fn next(&mut self) -> Result<Notice> {
        let line = self.0.next().await?.ok_or(Error::Closed)?;
        serde_json::from_slice(&line).map_err(|_| Error::Response("a line that is not a notice"))
    }
}

pub(super) fn request(method: &str, params: &Value) -> Vec<u8> {
    let message = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
    let mut line = message.to_string().into_bytes();
    line.push(b'\n');
    line
}

/// The result of an answer, or the core's refusal by its kind.
pub(super) fn answer<T: DeserializeOwned>(line: &[u8]) -> Result<T> {
    let mut message: Value =
        serde_json::from_slice(line).map_err(|_| Error::Response("a line that is not JSON"))?;
    if let Some(error) = message.get("error") {
        let kind = error["data"]["kind"].as_str().unwrap_or("");
        return Err(Error::Refused(Code::new(kind)));
    }
    serde_json::from_value(message.get_mut("result").map_or(Value::Null, Value::take))
        .map_err(|_| Error::Response("an answer of another shape"))
}
