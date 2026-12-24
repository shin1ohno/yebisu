//! Sends sealed pushes, one worker per device so that one slow device cannot
//! hold up another and the order per device stays.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use http_body_util::{BodyExt as _, Full};
use hyper::Request;
use hyper::body::Bytes;
use hyper::client::conn::http2;
use hyper_util::rt::{TokioExecutor, TokioIo};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use yebisu_bell_trial::book::unix_ms;
use yebisu_bell_trial::wire::card::{Card, collapse_id};
use yebisu_bell_trial::wire::frame::{b64, hex, unb64, unhex, uuid};
use yebisu_bell_trial::wire::keys::{Key, random};
use yebisu_bell_trial::wire::seal::{ALERT, seal};
use yebisu_bell_trial::{Error, Result};

use crate::devices::Devices;
use crate::mutant::Mutant;
use crate::record::Record;

const WAITING: usize = 64;
const ATTEMPTS: usize = 4;

pub struct Access {
    pub address: SocketAddr,
    pub key: Key,
    pub key_id: String,
    pub team_id: String,
    pub topic: String,
}

#[derive(Clone)]
struct Job {
    kind: &'static str,
    card: Card,
    result: Option<String>,
    open: usize,
}

pub struct Pusher {
    shared: Arc<Shared>,
    workers: Mutex<BTreeMap<String, mpsc::Sender<Job>>>,
}

struct Shared {
    access: Access,
    devices: Arc<Devices>,
    record: Arc<Record>,
    mutant: Mutant,
    /// The provider token; Apple wants it reused for a while.
    token: Mutex<Option<String>>,
}

impl Pusher {
    pub fn new(access: Access, devices: Arc<Devices>, record: Arc<Record>, mutant: Mutant) -> Self {
        Self {
            shared: Arc::new(Shared {
                access,
                devices,
                record,
                mutant,
                token: Mutex::default(),
            }),
            workers: Mutex::default(),
        }
    }

    pub async fn tell(&self, kind: &'static str, card: &Card, result: Option<&str>, open: usize) {
        for device in self.shared.devices.listening() {
            let job = Job {
                kind,
                card: card.clone(),
                result: result.map(str::to_owned),
                open,
            };
            let queue = self.queue(&device.id);
            // The worker ends only with the program.
            let _ = queue.send(job).await;
        }
    }

    fn queue(&self, device: &str) -> mpsc::Sender<Job> {
        let mut workers = self.workers.lock().unwrap_or_else(PoisonError::into_inner);
        workers
            .entry(device.to_owned())
            .or_insert_with(|| {
                let (sender, inbox) = mpsc::channel(WAITING);
                tokio::spawn(work(self.shared.clone(), device.to_owned(), inbox));
                sender
            })
            .clone()
    }
}

async fn work(shared: Arc<Shared>, device: String, mut inbox: mpsc::Receiver<Job>) {
    // Later than any number an earlier start of the program can have used.
    let mut seq = unix_ms();
    while let Some(job) = inbox.recv().await {
        if !shared.mutant.is("repeats-seq") {
            seq += 1;
        }
        if let Err(error) = push(&shared, &device, &job, seq).await {
            eprintln!("push failed: {error}");
        }
    }
}

async fn push(shared: &Shared, id: &str, job: &Job, seq: u64) -> Result<()> {
    let number: [u8; 16] = random()?;
    let mut pause = Duration::from_millis(100);
    for _ in 0..ATTEMPTS {
        // Looked up for every attempt: the device may be revoked or have a new
        // token by now.
        let Some(device) = shared.devices.listening().into_iter().find(|d| d.id == id) else {
            return Ok(());
        };
        let Some(token) = device.token.clone() else {
            return Ok(());
        };
        let line = json!({
            "push": hex(&number), "device": id, "question": job.card.question, "type": job.kind,
        });
        shared.record.write("push_sent", line.clone())?;
        let request = request(shared, &token, &device.seal, job, seq, &number)?;
        let answer = exchange(shared.access.address, request).await;
        let (status, reason) = answer.unwrap_or((0, "no answer".to_owned()));
        let mut result = line;
        result["status"] = json!(status);
        result["reason"] = json!(reason);
        shared.record.write("push_result", result)?;
        match (status, reason.as_str()) {
            (200, _) => return Ok(()),
            (410, _) => return shared.devices.drop_token(id, &token),
            (403, "ExpiredProviderToken") => {
                *shared.token.lock().unwrap_or_else(PoisonError::into_inner) = None;
            }
            (0 | 429 | 500..=599, _) if !shared.mutant.is("never-retries") => {
                tokio::time::sleep(pause).await;
                pause *= 2;
            }
            _ => return Ok(()),
        }
    }
    Ok(())
}

fn request(
    shared: &Shared,
    token: &str,
    device: &str,
    job: &Job,
    seq: u64,
    number: &[u8; 16],
) -> Result<Request<Full<Bytes>>> {
    let mutant = shared.mutant;
    let ask = job.kind == "ask";
    let plain = json!({
        "v": 1, "push": hex(number), "seq": seq, "type": job.kind,
        "card": ask.then_some(&job.card), "question": job.card.question,
        "result": job.result, "open": job.open, "now_ms": unix_ms(),
    });
    let public = unb64(device).ok_or(Error::Crypto("sealing key"))?;
    let info = if mutant.is("seals-for-activity") {
        yebisu_bell_trial::wire::seal::ACTIVITY
    } else {
        ALERT
    };
    let sealed = seal(&public, info, &serde_json::to_vec(&plain)?)?;
    let mut alert = json!({ "title": "yebisu", "body": "エージェントが待っています" });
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
    let body = serde_json::to_vec(&json!({ "aps": aps, "sealed": b64(&sealed) }))?;
    let question = unhex(&job.card.question).ok_or(Error::Crypto("question"))?;
    let collapse = if mutant.is("wrong-collapse") {
        "yebisu".to_owned()
    } else {
        collapse_id(&question)
    };
    Ok(Request::builder()
        .method("POST")
        .uri(format!("http://{}/3/device/{token}", shared.access.address))
        .header("authorization", format!("bearer {}", provider(shared)?))
        .header("apns-topic", &shared.access.topic)
        .header("apns-push-type", "alert")
        .header("apns-priority", "10")
        .header("apns-id", uuid(number))
        .header("apns-expiration", (job.card.expires_ms / 1000).to_string())
        .header("apns-collapse-id", collapse)
        .body(Full::new(Bytes::from(body)))?)
}

/// The JSON web token that Apple calls the provider token.
fn provider(shared: &Shared) -> Result<String> {
    let mut token = shared.token.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(token) = token.as_ref() {
        return Ok(token.clone());
    }
    let head = json!({ "alg": "ES256", "kid": shared.access.key_id });
    let claims = json!({ "iss": shared.access.team_id, "iat": unix_ms() / 1000 });
    let part = |value: &Value| b64(value.to_string().as_bytes());
    let signed = format!("{}.{}", part(&head), part(&claims));
    let signature = b64(&shared.access.key.sign(signed.as_bytes()));
    let fresh = format!("{signed}.{signature}");
    *token = Some(fresh.clone());
    Ok(fresh)
}

/// HTTP/2 without TLS, as the trial's fake Apple expects it.
async fn exchange(address: SocketAddr, request: Request<Full<Bytes>>) -> Result<(u16, String)> {
    let work = async {
        let stream = TcpStream::connect(address)
            .await
            .map_err(|source| Error::Io {
                action: "connect to Apple",
                source,
            })?;
        let (mut sender, connection) =
            http2::handshake(TokioExecutor::new(), TokioIo::new(stream)).await?;
        let driver = tokio::spawn(connection);
        let response = sender.send_request(request).await?;
        let status = response.status().as_u16();
        let body = response.into_body().collect().await?.to_bytes();
        driver.abort();
        let reason = serde_json::from_slice::<Value>(&body)
            .ok()
            .and_then(|body| body["reason"].as_str().map(str::to_owned));
        Ok((status, reason.unwrap_or_default()))
    };
    yebisu_bell_trial::client::within(Duration::from_secs(5), "a push", work).await
}
