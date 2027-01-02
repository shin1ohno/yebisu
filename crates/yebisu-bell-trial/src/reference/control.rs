//! `pair` and `revoke`, and the private socket they use.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::UnixStream;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use yebisu_bell_trial::{Error, Result};

use crate::config::state;
use crate::http::Hub;

fn io(source: std::io::Error) -> Error {
    Error::Io {
        action: "use the control socket",
        source,
    }
}

struct Line {
    reader: BufReader<OwnedReadHalf>,
    writer: OwnedWriteHalf,
}

impl Line {
    fn new(stream: UnixStream) -> Self {
        let (reader, writer) = stream.into_split();
        Self {
            reader: BufReader::new(reader),
            writer,
        }
    }

    async fn open() -> Result<Self> {
        let stream = UnixStream::connect(state()?.join("control.sock"))
            .await
            .map_err(io)?;
        Ok(Self::new(stream))
    }

    async fn say(&mut self, value: &Value) -> Result<()> {
        self.writer
            .write_all(format!("{value}\n").as_bytes())
            .await
            .map_err(io)
    }

    async fn hear(&mut self) -> Result<Value> {
        let mut line = String::new();
        self.reader.read_line(&mut line).await.map_err(io)?;
        Ok(serde_json::from_str(&line)?)
    }
}

pub async fn pair() -> Result<()> {
    let mut line = Line::open().await?;
    line.say(&json!({ "do": "pair" })).await?;
    println!("{}", line.hear().await?);
    let mut answer = String::new();
    BufReader::new(tokio::io::stdin())
        .read_line(&mut answer)
        .await
        .map_err(io)?;
    line.say(&json!({ "digits": answer.trim() })).await?;
    println!("{}", line.hear().await?);
    Ok(())
}

pub async fn revoke(device: &str) -> Result<()> {
    let mut line = Line::open().await?;
    line.say(&json!({ "do": "revoke", "device": device }))
        .await?;
    if line.hear().await?["ok"] == true {
        Ok(())
    } else {
        Err(Error::Usage("no such device".to_owned()))
    }
}

/// The program's side of one connection.
pub async fn serve(stream: UnixStream, hub: Arc<Hub>, url: Arc<str>) -> Result<()> {
    let mut line = Line::new(stream);
    let wish = line.hear().await?;
    match wish["do"].as_str() {
        Some("pair") => {
            let token = hub.devices.offer()?;
            line.say(&json!({ "url": url.replace("TOKEN", &token) }))
                .await?;
            // The person types after having seen the digits on the device.
            let claim = loop {
                if let Some(claim) = hub.devices.claimed(None) {
                    break claim;
                }
                tokio::time::sleep(Duration::from_millis(2)).await;
            };
            let digits = line.hear().await?["digits"].clone();
            let yes = digits == claim.code.as_str() || hub.mutant.is("pairs-without-consent");
            if yes {
                // On disk before the device learns of it.
                let device = &claim.device;
                let fields = json!({ "device": device.id, "kind": device.kind });
                hub.record.write("device_paired", fields)?;
            }
            hub.devices.decide(yes)?;
            line.say(&json!({ "ok": yes })).await
        }
        Some("revoke") => {
            let found = hub.revoke(wish["device"].as_str().unwrap_or_default())?;
            line.say(&json!({ "ok": found })).await
        }
        _ => line.say(&json!({ "ok": false })).await,
    }
}
