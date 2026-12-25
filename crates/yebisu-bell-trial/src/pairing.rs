//! Pairs a pretended device through the real way: `yebisu-bell pair` prints
//! the code, the device claims it, the person confirms at the hub.

use std::process::Stdio;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::process::{Child, ChildStdin};
use tokio::time::{Instant, sleep};

use crate::client::{Call, Client, Reply};
use crate::device::Device;
use crate::profile::Profile;
use crate::program::Launcher;
use crate::wire::frame::{Frame, b64, unb64, unhex};
use crate::wire::keys::Key;
use crate::{Error, Result};

const LONGEST_OUTPUT: usize = 256 * 1024;

/// One running `yebisu-bell pair`.
pub struct Offer {
    child: Child,
    input: Option<ChildStdin>,
    pub token: String,
    pub pin: [u8; 32],
}

pub enum Outcome {
    Approved { device: [u8; 16] },
    Refused(&'static str),
}

impl Offer {
    pub async fn open(launcher: &Launcher, arguments: &[String], limit: Duration) -> Result<Self> {
        let mut child = launcher
            .command(arguments)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|source| Error::Start {
                what: "the pair command",
                source,
            })?;
        let output = Arc::new(Mutex::new(String::new()));
        if let Some(mut pipe) = child.stdout.take() {
            let output = output.clone();
            tokio::spawn(async move {
                let mut buffer = vec![0; 4096];
                while let Ok(count @ 1..) = pipe.read(&mut buffer).await {
                    let mut text = output.lock().unwrap_or_else(PoisonError::into_inner);
                    if text.len() < LONGEST_OUTPUT {
                        text.push_str(&String::from_utf8_lossy(&buffer[..count]));
                    }
                }
            });
        }
        let input = child.stdin.take();
        let deadline = Instant::now() + limit;
        loop {
            let text = snapshot(&output);
            if let Some((token, pin)) = find_code(&text) {
                return Ok(Self {
                    child,
                    input,
                    token,
                    pin,
                });
            }
            if Instant::now() > deadline {
                return Err(Error::Pairing("no pairing code was printed"));
            }
            sleep(Duration::from_millis(5)).await;
        }
    }

    pub async fn claim(&self, client: &Client, device: &Device, token: &str) -> Result<Reply> {
        let mut keys = json!({ "everyday": b64(&device.everyday.public()) });
        if let Some(presence) = &device.presence {
            keys["presence"] = Value::String(b64(&presence.public()));
        }
        let body = json!({
            "v": 1,
            "token": token,
            "name": device.plan.name,
            "kind": device.plan.kind.word(),
            "keys": keys,
            "seal": b64(&device.seal.public()),
        });
        let body = serde_json::to_vec(&body)?;
        client.patient(Call::post("/v1/pair/claim", body)).await
    }

    /// Whether the hub's six digits are those of the keys this device sent.
    pub fn is_code(&self, device: &Device, claimed: &Value) -> bool {
        let token = unb64(&self.token);
        let nonce = claimed["nonce"].as_str().and_then(unb64);
        token.zip(nonce).is_some_and(|(token, nonce)| {
            let presence = device.presence.as_ref().map(Key::public);
            let keys = [
                device.everyday.public(),
                presence.unwrap_or_default(),
                device.seal.public(),
            ];
            claimed["code"] == six_digits(&token, &keys, &nonce).as_str()
        })
    }

    /// Types the device's digits at the hub, or others, then waits for what the
    /// device learns.
    pub async fn settle(
        mut self,
        profile: &Profile,
        client: &Client,
        claimed: &Reply,
        confirm: bool,
    ) -> Result<Outcome> {
        let limit = Duration::from_millis(profile.call_ms);
        let body = claimed
            .json()
            .filter(|_| claimed.is_success())
            .ok_or(Error::Pairing("the claim was refused"))?;
        let text = |name: &str| body[name].as_str().map(str::to_owned);
        let claim = text("claim").ok_or(Error::Pairing("the claim has no number"))?;
        let mut digits = text("code").ok_or(Error::Pairing("the claim has no digits"))?;
        if !confirm {
            let last = if digits.ends_with('1') { '2' } else { '1' };
            digits.pop();
            digits.push(last);
        }
        if let Some(input) = &mut self.input {
            // If the command has ended, the claim's state below tells why.
            let _ = input.write_all(format!("{digits}\n").as_bytes()).await;
            let _ = input.flush().await;
        }
        let outcome = wait_for_decision(client, &claim, limit).await;
        drop(self.input.take());
        let _ = tokio::time::timeout(Duration::from_secs(3), self.child.wait()).await;
        outcome
    }
}

/// `keys`: everyday, presence or empty, seal.
pub fn six_digits(token: &[u8], keys: &[Vec<u8>; 3], nonce: &[u8]) -> String {
    let mut frame = Frame::new("yebisu-bell-pair-v1").bytes(token);
    for key in keys {
        frame = frame.bytes(key);
    }
    let [a, b, c, d, ..] = frame.bytes(nonce).sha256();
    format!("{:06}", u32::from_be_bytes([a, b, c, d]) % 1_000_000)
}

async fn wait_for_decision(client: &Client, claim: &str, limit: Duration) -> Result<Outcome> {
    let deadline = Instant::now() + limit;
    let path = format!("/v1/pair/claim/{claim}");
    while Instant::now() < deadline {
        let reply = client.call(Call::get(&path)).await?;
        let body = reply.json().unwrap_or_default();
        match body["state"].as_str() {
            Some("approved") => {
                let device = body["device"]
                    .as_str()
                    .and_then(unhex)
                    .ok_or(Error::Pairing("approved without a device identifier"))?;
                return Ok(Outcome::Approved { device });
            }
            Some("denied") => return Ok(Outcome::Refused("denied")),
            Some("expired") => return Ok(Outcome::Refused("expired")),
            _ => sleep(Duration::from_millis(10)).await,
        }
    }
    Err(Error::Pairing("the claim was never decided"))
}

fn snapshot(output: &Mutex<String>) -> String {
    output
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// Finds `https://ADDRESS:PORT/pair#t=TOKEN&fp=FINGERPRINT` in any output.
pub fn find_code(text: &str) -> Option<(String, [u8; 32])> {
    let start = text.find("https://")?;
    let url = text[start..]
        .split(|c: char| c.is_whitespace() || c == '"')
        .next()?;
    // A code that is still being printed has no end yet.
    if start + url.len() == text.len() {
        return None;
    }
    let (_, fragment) = url.split_once('#')?;
    let fragment = fragment.replace("\\u0026", "&");
    let field = |name: &str| {
        fragment
            .split('&')
            .find_map(|pair| pair.strip_prefix(name)?.strip_prefix('='))
            .map(str::to_owned)
    };
    Some((field("t")?, unhex(&field("fp")?)?))
}
