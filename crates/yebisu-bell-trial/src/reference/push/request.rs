//! One request to Apple.

use std::net::SocketAddr;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use http_body_util::{BodyExt as _, Full};
use hyper::Request;
use hyper::body::Bytes;
use hyper::client::conn::{http1, http2};
use hyper_util::rt::{TokioExecutor, TokioIo};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use yebisu_bell_trial::book::unix_ms;
use yebisu_bell_trial::wire::card::collapse_id;
use yebisu_bell_trial::wire::frame::{b64, hex, unb64, unhex, uuid};
use yebisu_bell_trial::wire::keys::{Key, random};
use yebisu_bell_trial::wire::seal::{ACTIVITY, ALERT, seal};
use yebisu_bell_trial::{Error, Result};

use super::{Job, plain};
use crate::mutant::Mutant;

/// Apple's limit for the whole payload.
const LONGEST: usize = 4096;

pub struct Access {
    pub address: SocketAddr,
    pub key: Key,
    pub key_id: String,
    pub team_id: String,
    pub topic: String,
}

pub struct Sender {
    access: Access,
    mutant: Mutant,
    /// The provider token; Apple wants it reused for a while.
    token: Mutex<Option<String>>,
}

impl Sender {
    pub fn new(access: Access, mutant: Mutant) -> Self {
        Self {
            access,
            mutant,
            token: Mutex::default(),
        }
    }

    pub fn forget_token(&self) {
        *self.token.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// The JSON web token that Apple calls the provider token.
    fn provider(&self) -> Result<String> {
        let mut token = self.token.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(token) = token.as_ref()
            && !self.mutant.is("signs-every-push")
        {
            return Ok(token.clone());
        }
        let head = json!({ "alg": "ES256", "kid": self.access.key_id });
        let mut claims = json!({ "iss": self.access.team_id, "iat": unix_ms() / 1000 });
        if self.mutant.is("signs-every-push") {
            // Two tokens of the same second are equal otherwise.
            claims["n"] = json!(hex(&random::<4>()?));
        }
        let part = |value: &Value| b64(value.to_string().as_bytes());
        let signed = format!("{}.{}", part(&head), part(&claims));
        let signature = b64(&self.access.key.sign(signed.as_bytes()));
        let fresh = format!("{signed}.{signature}");
        *token = Some(fresh.clone());
        Ok(fresh)
    }

    /// HTTP/2 without TLS, as the trial's fake Apple expects it.
    pub async fn exchange(&self, request: Request<Full<Bytes>>) -> Result<(u16, String)> {
        let work = async {
            let stream = TcpStream::connect(self.access.address)
                .await
                .map_err(|source| Error::Io {
                    action: "connect to Apple",
                    source,
                })?;
            let stream = TokioIo::new(stream);
            let response = if self.mutant.is("speaks-http-1") {
                let (mut sender, connection) = http1::handshake(stream).await?;
                tokio::spawn(connection);
                sender.send_request(request).await?
            } else {
                let (mut sender, connection) =
                    http2::handshake(TokioExecutor::new(), stream).await?;
                tokio::spawn(connection);
                sender.send_request(request).await?
            };
            let status = response.status().as_u16();
            let body = response.into_body().collect().await?.to_bytes();
            let reason = serde_json::from_slice::<Value>(&body)
                .ok()
                .and_then(|body| body["reason"].as_str().map(str::to_owned));
            Ok((status, reason.unwrap_or_default()))
        };
        yebisu_bell_trial::client::within(Duration::from_secs(5), "a push", work).await
    }
}

pub fn request(
    sender: &Sender,
    token: &str,
    device: &str,
    job: &Job,
    seq: u64,
    number: &[u8; 16],
) -> Result<Request<Full<Bytes>>> {
    let mutant = sender.mutant;
    let ask = job.kind == "ask";
    let name = hex(number);
    let text = if ask {
        "エージェントが待っています"
    } else {
        "更新があります"
    };
    let mut alert = json!({ "title": "yebisu", "body": text });
    if mutant.is("shows-the-text-to-apple") {
        alert["subtitle"] = json!(job.card.body);
    }
    let mut aps = json!({ "alert": alert, "mutable-content": 1, "thread-id": "yebisu" });
    if ask {
        aps["interruption-level"] = json!("time-sensitive");
        aps["sound"] = json!("default");
    } else {
        aps["interruption-level"] = json!("passive");
    }
    let public = unb64(device).ok_or(Error::Crypto("sealing key"))?;
    let info = if mutant.is("seals-for-activity") {
        ACTIVITY
    } else {
        ALERT
    };
    let body = |brief: bool| -> Result<Vec<u8>> {
        let plain = serde_json::to_vec(&plain(job, seq, &name, brief))?;
        let sealed = b64(&seal(&public, info, &plain)?);
        let payload = json!({ "aps": aps, "push": name, "sealed": sealed });
        Ok(serde_json::to_vec(&payload)?)
    };
    let mut payload = body(mutant.is("sends-only-briefs"))?;
    if payload.len() > LONGEST && !mutant.is("sends-long-pushes") {
        payload = body(true)?;
    }
    let question = unhex(&job.card.question).ok_or(Error::Crypto("question"))?;
    let collapse = if mutant.is("wrong-collapse") {
        "yebisu".to_owned()
    } else {
        collapse_id(&question)
    };
    let mut expires = job.card.expires_ms / 1000;
    if !ask {
        expires = expires.max(unix_ms() / 1000 + 86_400);
    }
    Ok(Request::builder()
        .method("POST")
        .uri(format!("http://{}/3/device/{token}", sender.access.address))
        .header("authorization", format!("bearer {}", sender.provider()?))
        .header("apns-topic", &sender.access.topic)
        .header("apns-push-type", "alert")
        .header("apns-priority", "10")
        .header("apns-id", uuid(number))
        .header("apns-expiration", expires.to_string())
        .header("apns-collapse-id", collapse)
        .body(Full::new(Bytes::from(payload)))?)
}
