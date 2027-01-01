//! The hub's side of the door: `GET /v1/link`. Whoever comes in has to prove an
//! identity first, and then that this identity is linked or brings the token of
//! the open join code. Until then it has cost one small message and a few
//! seconds of a place that a stranger does not keep.

use super::{
    Error, GREETING, Result, Why,
    book::{self, Book, Satellite},
    far,
    frames::{MAX_FROM_HUB, MAX_FROM_SATELLITE, MAX_GREETING, Reading, Writing},
    held::{Heard, Held},
    lane::Lane,
    notes::Notes,
    wire::{Hello, Known, Listed, MAX_TOLD, PATH, PROTOCOL, Proof, Sent, VERSION, Verdict},
};
use crate::{
    auth::{Age, decode, encode},
    clock::SharedClock,
    devices::Devices,
    http::{Guest, Place, Refusal},
    hub::{Hub, SharedRecord},
    random, record,
};
use axum::{
    Extension, Router,
    extract::{Request, State},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse as _, Response},
    routing::get,
};
use hyper_util::rt::TokioIo;
use serde::Serialize;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock, PoisonError},
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    sync::watch,
    time::timeout,
};
use yebisu_bell_core::{
    id::{DeviceId, HostId},
    session::verify_link,
};

type Addresses = watch::Receiver<Arc<Vec<String>>>;

/// What the hub has when the door is made. The server opens the port, and only
/// then are its addresses known.
pub(crate) struct DoorParts {
    pub(crate) name: String,
    pub(crate) hub: Hub,
    pub(crate) devices: Arc<Devices>,
    pub(crate) book: Arc<Book>,
    pub(crate) record: SharedRecord,
    /// Lines of satellites that the record already has.
    pub(crate) copied: Vec<record::Copied>,
    pub(crate) clock: SharedClock,
}

pub(super) struct Inner {
    name: String,
    pub(super) hub: Hub,
    pub(super) devices: Arc<Devices>,
    pub(super) book: Arc<Book>,
    pub(super) notes: Notes,
    clock: SharedClock,
    age: Mutex<Age>,
    addresses: OnceLock<Addresses>,
    lanes: Mutex<HashMap<HostId, Arc<Lane>>>,
    pub(super) held: Held,
}

#[derive(Clone)]
pub(crate) struct Door(pub(super) Arc<Inner>);

impl Door {
    pub(crate) fn new(parts: DoorParts) -> Self {
        Self(Arc::new(Inner {
            name: parts.name,
            hub: parts.hub,
            devices: parts.devices,
            book: parts.book,
            notes: Notes::new(parts.record, parts.clock.clone(), parts.copied),
            age: Mutex::new(Age::new(&*parts.clock)),
            clock: parts.clock,
            addresses: OnceLock::new(),
            lanes: Mutex::default(),
            held: Held::default(),
        }))
    }

    /// The route, for [`crate::http::Options::extra`].
    pub(crate) fn router(&self) -> Router {
        Router::new()
            .route(PATH, get(knock))
            .with_state(self.clone())
    }

    /// Lets hosts in, now that this hub can tell them where it is.
    pub(crate) fn open(&self, addresses: Addresses) {
        let _ = self.0.addresses.set(addresses);
    }

    /// Waits for a moment until no linked host lets `gone` answer any more, and
    /// says which ones have not confirmed that.
    pub(crate) async fn heard(&self, gone: &[DeviceId]) -> Heard {
        let linked = self.0.book.list();
        self.0.held.heard(linked, gone).await
    }
}

async fn knock(
    State(door): State<Door>,
    Extension(place): Extension<Place>,
    mut request: Request,
) -> Response {
    let wants = request
        .headers()
        .get(header::UPGRADE)
        .is_some_and(|name| name.as_bytes().eq_ignore_ascii_case(PROTOCOL.as_bytes()));
    if !wants || door.0.addresses.get().is_none() {
        return Refusal::MALFORMED.into_response();
    }
    let upgrade = hyper::upgrade::on(&mut request);
    tokio::spawn(async move {
        if let Ok(Ok(stream)) = timeout(GREETING, upgrade).await {
            // Whatever ends a link is over with it. The satellite dials again.
            let _ = door.0.greet(TokioIo::new(stream), &place).await;
        }
    });
    let mut response = StatusCode::SWITCHING_PROTOCOLS.into_response();
    let headers = response.headers_mut();
    headers.insert(header::CONNECTION, HeaderValue::from_static("upgrade"));
    headers.insert(header::UPGRADE, HeaderValue::from_static(PROTOCOL));
    response
}

impl Inner {
    /// Milliseconds since the start, this host's sleep included.
    pub(super) fn age_ms(&self) -> u64 {
        let mut age = self.age.lock().unwrap_or_else(PoisonError::into_inner);
        age.now(&*self.clock)
    }

    pub(super) fn addresses(&self) -> Result<Addresses> {
        self.addresses.get().cloned().ok_or(Error::Gone)
    }

    pub(super) fn known(&self, host: &HostId) -> Result<Known> {
        let devices = self.devices.list().into_iter().map(|device| Listed {
            device: device.device,
            name: device.name,
            kind: device.kind,
            keys: device.keys,
            seal: device.seal,
            enrolled_by: device.enrolled_by,
            voucher: device.voucher,
            endorsements: device.endorsements,
        });
        let mut removed = self.devices.removed();
        removed.drain(..removed.len().saturating_sub(MAX_TOLD));
        Ok(Known {
            number: None,
            removed,
            name: self.name.clone(),
            called: self.book.name(host),
            addresses: self.addresses()?.borrow().to_vec(),
            devices: devices.collect(),
        })
    }

    pub(super) fn sent<T: Serialize>(&self, say: T) -> Sent<T> {
        Sent {
            at: self.age_ms(),
            say,
        }
    }

    async fn greet<S>(self: Arc<Self>, stream: S, place: &Place) -> Result<()>
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let (reading, writing) = tokio::io::split(stream);
        let mut reading = Reading::new(reading, Vec::new(), MAX_GREETING);
        let mut writing = Writing::new(writing, MAX_FROM_HUB);
        let nonce = random::bytes().map_err(|_| Error::Gone)?;
        let hello = Hello {
            v: VERSION,
            hub: self.hub.host(),
            nonce: encode(&nonce),
        };
        writing.send(&hello).await?;
        let proof: Proof = timeout(GREETING, reading.next())
            .await
            .map_err(|_| Error::Gone)??;
        let host = proof.host;
        let verdict = match self.judge(proof, &nonce).await {
            Ok(come_in) => come_in,
            Err(why) => {
                writing.send(&self.sent(Verdict::Refused(why))).await?;
                writing.close().await;
                return Err(Error::Refused(why));
            }
        };
        place.prove(Guest::Host(host));
        let known = Box::new(self.known(&host)?);
        writing.send(&self.sent(Verdict::Welcome(known))).await?;
        if verdict == Welcome::Joined {
            // It writes down its hub now and then comes back.
            writing.close().await;
            return Ok(());
        }
        reading.allow(MAX_FROM_SATELLITE);
        let lane = {
            let mut lanes = self.lanes.lock().unwrap_or_else(PoisonError::into_inner);
            lanes.retain(|host, _| self.book.knows(host));
            Arc::clone(lanes.entry(host).or_default())
        };
        let ended = far::run(&self, host, lane, reading, writing).await;
        if !self.book.knows(&host) {
            // Unlinked while it was coming in: nothing of it stays.
            self.hub.detach(&host);
        }
        ended
    }

    async fn judge(&self, proof: Proof, nonce: &[u8; 32]) -> Result<Welcome, Why> {
        if proof.v != VERSION {
            return Err(Why::OtherVersion);
        }
        let hub = self.hub.host();
        verify_link(&hub, &proof.host, nonce, &proof.identity, &proof.signature)
            .map_err(|_| Why::BadProof)?;
        if proof.host == hub {
            // A copy of this very state directory.
            return Err(Why::BadProof);
        }
        let Some(token) = proof.join else {
            if !self.book.knows(&proof.host) {
                return Err(Why::NotLinked);
            }
            return Ok(Welcome::Back);
        };
        let token = decode(&token).ok_or(Why::NoSuchCode)?;
        let new = Satellite {
            host: proof.host,
            name: book::plain(&proof.name),
            joined_ms: self.clock.wall_ms(),
        };
        let (book, own) = (Arc::clone(&self.book), self.name.clone());
        tokio::task::spawn_blocking(move || book.enter(&token, new, &own))
            .await
            .map_err(|_| Why::Failed)??;
        Ok(Welcome::Joined)
    }
}

/// How a host came in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Welcome {
    Joined,
    Back,
}
