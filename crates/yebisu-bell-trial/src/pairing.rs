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
use crate::wire::frame::{b64, unb64, unhex};
use crate::{Error, Result};

const LONGEST_OUTPUT: usize = 256 * 1024;

/// One running `yebisu-bell pair`.
pub struct Offer {
    child: Child,
    input: Option<ChildStdin>,
    output: Arc<Mutex<String>>,
    pub token: String,
    pub pin: [u8; 32],
    /// Output before this position belongs to the code, not to the digits.
    seen: usize,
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
                    output,
                    token,
                    pin,
                    seen: text.len(),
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
        client
            .call(Call::post("/v1/pair/claim", serde_json::to_vec(&body)?))
            .await
    }

    /// Compares the digits as a person does and answers at the hub, then waits
    /// for what the device learns.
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
        let claim = body[&profile.claim_field]
            .as_str()
            .ok_or(Error::Pairing("the claim has no number"))?
            .to_owned();
        let shown = self.wait_for_digits(Duration::from_secs(2)).await;
        let digits = body[&profile.digits_field].as_str().map(str::to_owned);
        if let (Some(hub), Some(phone)) = (&shown, &digits)
            && hub != phone
        {
            return Err(Error::Pairing("hub and device show different digits"));
        }
        // A hub that shows the digits asks whether they are equal; a hub that
        // shows none wants them typed in.
        let line = match (confirm, shown, digits) {
            (false, ..) => "no\n".to_owned(),
            (true, None, Some(digits)) => format!("{digits}\n"),
            (true, ..) => "yes\n".to_owned(),
        };
        if let Some(input) = &mut self.input {
            // If the command has ended, the claim's state below tells why.
            let _ = input.write_all(line.as_bytes()).await;
            let _ = input.flush().await;
        }
        let outcome = wait_for_decision(client, &claim, limit).await;
        drop(self.input.take());
        let _ = tokio::time::timeout(Duration::from_secs(3), self.child.wait()).await;
        outcome
    }

    async fn wait_for_digits(&self, limit: Duration) -> Option<String> {
        let deadline = Instant::now() + limit;
        while Instant::now() < deadline {
            let text = snapshot(&self.output);
            if let Some(digits) = text.get(self.seen..).and_then(find_digits) {
                return Some(digits);
            }
            sleep(Duration::from_millis(5)).await;
        }
        None
    }
}

async fn wait_for_decision(client: &Client, claim: &str, limit: Duration) -> Result<Outcome> {
    let deadline = Instant::now() + limit;
    let path = format!("/v1/pair/claim/{claim}");
    while Instant::now() < deadline {
        let reply = client.call(Call::get(&path)).await?;
        let body = reply.json().unwrap_or_default();
        match word(&body, &["waiting", "approved", "denied", "expired"]) {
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

/// The contract names these words but not the field they stand in.
fn word<'a>(body: &Value, words: &[&'a str]) -> Option<&'a str> {
    let fields = body.as_object()?;
    words
        .iter()
        .find(|word| fields.values().any(|value| value.as_str() == Some(word)))
        .copied()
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
    let pin = field("fp")?;
    let pin = unhex(&pin.replace(':', "").to_ascii_lowercase())
        .or_else(|| unb64(&pin)?.try_into().ok())?;
    Some((field("t")?, pin))
}

/// Six digits that stand alone, also when written as `123 456`.
pub fn find_digits(text: &str) -> Option<String> {
    let mut run = String::new();
    let mut gap = false;
    for c in text.chars().chain(['\n']) {
        match c {
            '0'..='9' => {
                run.push(c);
                gap = false;
            }
            ' ' if run.len() == 3 && !gap => gap = true,
            _ => {
                if run.len() == 6 && !c.is_alphanumeric() {
                    return Some(run);
                }
                run.clear();
                gap = false;
            }
        }
    }
    None
}
