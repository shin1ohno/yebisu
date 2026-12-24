//! A fake push service. It answers as Apple documents, is as strict as Apple
//! where that is known, and keeps every request.

use std::collections::{BTreeMap, VecDeque};
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use http_body_util::{BodyExt as _, Full, Limited};
use hyper::body::{Bytes, Incoming};
use hyper::service::service_fn;
use hyper::{HeaderMap, Request, Response};
use hyper_util::rt::{TokioExecutor, TokioIo};
use hyper_util::server::conn::auto;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::task::{JoinHandle, JoinSet};

use crate::apns::{self, Provider, Push};
use crate::book::Book;
use crate::evidence::{Finding, PushFacts};
use crate::schedule::AppleAnswer;
use crate::wire::frame::hex;
use crate::wire::keys::{Key, random};
use crate::{Error, Result};

/// A push that Apple accepted, on its way to a device.
#[derive(Clone, Debug)]
pub struct Parcel {
    pub device: String,
    pub collapse: String,
    pub sealed: Vec<u8>,
    /// False for a push that an attacker sent.
    pub real: bool,
}

struct Token {
    device: String,
    /// The device's sealing key: the runner may read what Apple could not.
    seal: Key,
    dead: bool,
    script: VecDeque<AppleAnswer>,
}

pub struct Apple {
    address: SocketAddr,
    shared: Arc<Shared>,
    server: JoinHandle<()>,
}

struct Shared {
    tokens: Mutex<BTreeMap<String, Token>>,
    provider: Provider,
    book: Arc<Book>,
    deliver: Deliver,
}

/// Hands an accepted push to its device.
pub type Deliver = Box<dyn Fn(Parcel) + Send + Sync>;

impl Drop for Apple {
    fn drop(&mut self) {
        self.server.abort();
    }
}

impl Apple {
    pub async fn start(provider: Provider, book: Arc<Book>, deliver: Deliver) -> Result<Self> {
        let io = |source| Error::Io {
            action: "open the fake push service",
            source,
        };
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .map_err(io)?;
        let address = listener.local_addr().map_err(io)?;
        let shared = Arc::new(Shared {
            tokens: Mutex::default(),
            provider,
            book,
            deliver,
        });
        let server = tokio::spawn(serve(listener, shared.clone()));
        Ok(Self {
            address,
            shared,
            server,
        })
    }

    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// Gives the device a fresh token; its earlier ones die, as after a
    /// reinstallation.
    pub fn register(&self, device: &str, seal: &Key) -> Result<String> {
        let token = hex(&random::<32>()?);
        self.shared.with(|tokens| {
            for old in tokens.values_mut().filter(|old| old.device == device) {
                old.dead = true;
            }
            tokens.insert(
                token.clone(),
                Token {
                    device: device.to_owned(),
                    seal: seal.clone(),
                    dead: false,
                    script: VecDeque::new(),
                },
            );
        });
        Ok(token)
    }

    pub fn script(&self, device: &str, answers: &[AppleAnswer]) {
        self.shared.with(|tokens| {
            for token in tokens
                .values_mut()
                .filter(|token| token.device == device && !token.dead)
            {
                token.script.extend(answers.iter().cloned());
            }
        });
    }
}

impl Shared {
    fn with<R>(&self, change: impl FnOnce(&mut BTreeMap<String, Token>) -> R) -> R {
        change(&mut self.tokens.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

async fn serve(listener: TcpListener, shared: Arc<Shared>) {
    let mut connections = JoinSet::new();
    loop {
        let Ok((stream, _)) = listener.accept().await else {
            // The listener lives as long as the run; a failed accept is over.
            continue;
        };
        while connections.try_join_next().is_some() {}
        let shared = shared.clone();
        connections.spawn(async move {
            let service = service_fn(move |request| {
                let shared = shared.clone();
                async move { answer(request, &shared).await }
            });
            // Real Apple speaks HTTP/2 only; HTTP/1.1 is accepted so that a
            // plain test client works too.
            let _ = auto::Builder::new(TokioExecutor::new())
                .serve_connection(TokioIo::new(stream), service)
                .await;
        });
    }
}

type Sent = std::result::Result<Response<Full<Bytes>>, std::io::Error>;

async fn answer(request: Request<Incoming>, shared: &Shared) -> Sent {
    let (parts, body) = request.into_parts();
    let path = parts.uri.path().to_owned();
    let Ok(body) = Limited::new(body, 64 * 1024).collect().await else {
        // The program ended in the middle of sending: Apple got no request.
        return Err(std::io::ErrorKind::UnexpectedEof.into());
    };
    let body = body.to_bytes().to_vec();
    let at = shared.book.now();
    let token = path.strip_prefix("/3/device/").unwrap_or_default();
    let known = shared.with(|tokens| {
        tokens.get_mut(token).map(|entry| {
            let scripted = entry.script.pop_front();
            (
                entry.device.clone(),
                entry.seal.clone(),
                entry.dead,
                scripted,
            )
        })
    });
    let Some((device, seal, dead, scripted)) = known else {
        shared.book.find(Finding::fault(
            "push_token",
            None,
            "a push was sent to a token no device ever registered",
        ));
        return Ok(respond(&parts.headers, 400, "BadDeviceToken"));
    };
    let push = Push::read(&parts.headers, &body, &seal);
    let mut refusal = apns::refusal(&parts, &body, &shared.provider);
    for finding in push.problems(&parts.headers, &body) {
        shared.book.find(finding);
    }
    if let Some((_, reason)) = refusal {
        shared.book.find(Finding::fault(
            "push_refused",
            None,
            format!("Apple would refuse this push: {reason}"),
        ));
    } else if dead {
        refusal = Some((410, "Unregistered"));
    }
    let (status, reason) = match (&refusal, &scripted) {
        (Some((status, reason)), _) => (*status, (*reason).to_owned()),
        (None, Some(planned)) => (planned.status, planned.reason.clone()),
        (None, None) => (200, String::new()),
    };
    if let Some(card) = &push.card {
        crate::directory::observe(&shared.book, card);
    }
    let index = shared.book.with(|evidence| {
        evidence.pushes.push(PushFacts {
            device: device.clone(),
            at,
            answered_at: at,
            done: false,
            push: push.id.clone(),
            status,
            reason: reason.clone(),
            kind: push.kind.clone(),
            question: push.question.clone(),
            seq: push.seq,
            digest: push
                .card
                .as_ref()
                .map(|card| card.digest.clone())
                .unwrap_or_default(),
        });
        evidence.pushes.len() - 1
    });
    if let Some(delay) = scripted
        .map(|planned| planned.delay_ms)
        .filter(|ms| *ms > 0)
    {
        tokio::time::sleep(Duration::from_millis(delay)).await;
    }
    if status == 410 {
        shared.with(|tokens| {
            if let Some(entry) = tokens.get_mut(token) {
                entry.dead = true;
            }
        });
    }
    if status == 200 {
        let parcel = Parcel {
            device,
            collapse: header(&parts.headers, "apns-collapse-id").to_owned(),
            sealed: push.sealed,
            real: true,
        };
        (shared.deliver)(parcel);
    }
    let done = shared.book.now();
    shared.book.with(|evidence| {
        if let Some(entry) = evidence.pushes.get_mut(index) {
            entry.answered_at = done;
            entry.done = true;
        }
    });
    if status == 0 {
        // A connection that breaks before Apple answers.
        return Err(std::io::ErrorKind::ConnectionReset.into());
    }
    Ok(respond(&parts.headers, status, &reason))
}

pub fn header<'a>(headers: &'a HeaderMap, name: &str) -> &'a str {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
}

fn respond(headers: &HeaderMap, status: u16, reason: &str) -> Response<Full<Bytes>> {
    let body = match status {
        200 => Vec::new(),
        410 => reason_body(json!({ "reason": reason, "timestamp": crate::book::unix_ms() })),
        _ => reason_body(json!({ "reason": reason })),
    };
    let mut response = Response::new(Full::new(Bytes::from(body)));
    if let Ok(status) = hyper::StatusCode::from_u16(status) {
        *response.status_mut() = status;
    }
    if let Some(id) = headers.get("apns-id") {
        response.headers_mut().insert("apns-id", id.clone());
    }
    response
}

fn reason_body(value: Value) -> Vec<u8> {
    value.to_string().into_bytes()
}
