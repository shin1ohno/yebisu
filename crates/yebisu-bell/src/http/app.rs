//! The routes, and what the handlers share: who is asking, and what ends when
//! that device is revoked.

use super::{
    Limits, blocking, devices, endorsements,
    listener::Peer,
    places::{Guest, Place, Places},
    questions,
    reply::{Refusal, Reply, harden, json, parse_versioned, read},
    strangers::Strangers,
    terminal,
};
use crate::{
    Error, Result,
    auth::{Auth, Session},
    clock::SharedClock,
    devices::{Devices, NewDevice},
    hub::{Hub, SharedRecord},
};
use axum::{
    Router,
    body::Body,
    extract::FromRequestParts,
    extract::State,
    http::{header::AUTHORIZATION, request::Parts},
    routing::{delete, get, post, put},
};
use serde::{Serialize, de::DeserializeOwned};
use std::{future::Future, sync::Arc};
use tokio::sync::watch;
use yebisu_bell_core::{
    id::{DeviceId, HostId},
    record::Event,
};

pub(crate) struct App {
    pub(crate) auth: Auth,
    pub(crate) hub: Hub,
    pub(crate) devices: Arc<Devices>,
    pub(crate) record: SharedRecord,
    pub(crate) clock: SharedClock,
    pub(crate) addresses: watch::Receiver<Arc<Vec<String>>>,
    pub(crate) limits: Limits,
    pub(crate) strangers: Strangers,
    pub(super) places: Places,
}

pub(super) fn router(app: Arc<App>, extra: Router) -> Router {
    Router::new()
        .route("/v1/ping", get(ping))
        .route("/v1/pair/claim", post(devices::claim))
        .route("/v1/pair/claim/{claim}", get(devices::claim_state))
        .route("/v1/session/challenge", post(devices::challenge))
        .route("/v1/session", post(devices::sign_in))
        .route("/v1/elevate", post(devices::elevate))
        .route("/v1/push", put(devices::push))
        .route("/v1/devices/watch", post(devices::enrol_watch))
        .route("/v1/devices/self", delete(devices::unpair))
        .route("/v1/endorsements", get(endorsements::waiting))
        .route("/v1/endorse", post(endorsements::endorse))
        .route("/v1/answer", post(questions::answer))
        .route("/v1/receipts", post(questions::receipts))
        .route("/v1/state", get(questions::state))
        .route("/v1/questions/{question}", get(questions::evidence))
        .route("/v1/questions/{question}/changes", get(questions::changes))
        .route("/v1/agents/{agent}/screen", get(terminal::screen))
        .route("/v1/agents/{agent}/input", post(terminal::input))
        .with_state(app)
        .merge(extra)
        .layer(axum::middleware::map_response(harden))
}

#[derive(Serialize)]
struct Pong {
    v: u8,
    hub: HostId,
    now_ms: u64,
}

async fn ping(State(app): State<Arc<App>>) -> Reply {
    json(
        &Pong {
            v: 1,
            hub: app.hub.host(),
            now_ms: app.clock.wall_ms(),
        },
        super::reply::MAX_JSON,
    )
}

/// A handler that takes a [`Session`] is reached only with a valid bearer token.
/// It is looked at before anything of the body is.
impl FromRequestParts<Arc<App>> for Session {
    type Rejection = Refusal;

    async fn from_request_parts(parts: &mut Parts, app: &Arc<App>) -> Result<Self, Refusal> {
        let bearer = parts
            .headers
            .get(AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.split_once(' '))
            .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
            .map(|(_, token)| token.trim())
            .ok_or(Refusal::UNAUTHORIZED)?;
        let session = app.auth.session(bearer).ok_or(Refusal::UNAUTHORIZED)?;
        if let Some(place) = parts.extensions.get::<Place>() {
            app.proved(&session.device, place);
        }
        Ok(session)
    }
}

impl App {
    /// Does `work` for `session`, unless its device is revoked before it is
    /// done: then the device learns nothing more, however long the wait was.
    pub(super) async fn guarded(
        &self,
        session: &Session,
        work: impl Future<Output = Reply>,
    ) -> Reply {
        let mut roster = self.devices.roster();
        let device = session.device;
        tokio::select! {
            biased;
            // Also when the store itself is gone.
            _ = roster.wait_for(|roster| !roster.contains_key(&device)) => {
                Err(Refusal::UNAUTHORIZED)
            }
            reply = work => reply,
        }
    }

    pub(super) async fn body(&self, body: Body) -> Result<Vec<u8>, Refusal> {
        read(body, self.limits.body).await
    }

    pub(super) async fn json<T: DeserializeOwned>(&self, body: Body) -> Result<T, Refusal> {
        parse_versioned(&self.body(body).await?)
    }

    /// Counts an envelope nobody paired has signed, and says so.
    pub(super) fn unsigned(&self, peer: Peer) -> Refusal {
        match self.auth.unsigned(peer.0) {
            Ok(()) => Refusal::UNAUTHORIZED,
            Err(limited) => limited.into(),
        }
    }

    /// Notes that the device at `place` proved itself. The time is for the owner's
    /// list of devices only, so a failed write is left to the next one.
    pub(super) fn proved(self: &Arc<Self>, device: &DeviceId, place: &Place) {
        let who = Guest::Device(*device);
        place.prove(who);
        // Revoked at this very moment: whichever comes last sees the other.
        if self.devices.get(device).is_none() {
            self.places.forget(who);
        }
        if self.devices.contact(device, self.clock.wall_ms()) {
            let devices = Arc::clone(&self.devices);
            tokio::task::spawn_blocking(move || devices.save());
        }
    }

    /// Runs `work` to its end even when the request that asked for it is
    /// dropped because the device hung up.
    async fn finish<T: Send + 'static>(
        work: impl Future<Output = Result<T>> + Send + 'static,
    ) -> Result<T> {
        tokio::spawn(work)
            .await
            .map_err(|_| Error::Stopped("a request task"))?
    }

    /// Stores an approved device and records it.
    pub(super) async fn store(self: &Arc<Self>, new: NewDevice) -> Result<DeviceId> {
        let app = Arc::clone(self);
        Self::finish(async move { app.store_now(new).await }).await
    }

    /// Without its line in the record a device is not paired. One that was paired
    /// before stays as it was.
    async fn store_now(&self, new: NewDevice) -> Result<DeviceId> {
        let kind = new.kind.name().to_owned();
        let (devices, now) = (Arc::clone(&self.devices), self.clock.wall_ms());
        let (device, before) = blocking(move || devices.enter(new, now)).await?;
        let line = Event::DevicePaired {
            device,
            kind,
            by: None,
        };
        if let Err(error) = self.record.write(vec![line]).await {
            self.devices.take_back(&device, before);
            self.save().await?;
            return Err(error);
        }
        Ok(device)
    }

    pub(super) async fn save(&self) -> Result<()> {
        let devices = Arc::clone(&self.devices);
        blocking(move || devices.save()).await
    }

    /// The device has no right left when this first waits.
    pub(super) async fn revoke(self: &Arc<Self>, device: &DeviceId) -> Result<Vec<DeviceId>> {
        let gone = self.devices.forget(device);
        if gone.is_empty() {
            return Err(Error::NotFound("device"));
        }
        for device in &gone {
            self.places.forget(Guest::Device(*device));
        }
        let app = Arc::clone(self);
        Self::finish(async move {
            let saved = app.save().await;
            let line = |device: &DeviceId| Event::DeviceRevoked { device: *device };
            let noted = app.record.write(gone.iter().map(line).collect()).await;
            saved.and(noted).map(|()| gone)
        })
        .await
    }
}
