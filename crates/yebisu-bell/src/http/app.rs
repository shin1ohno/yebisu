//! The routes, and what the handlers share: who is asking, and what ends when
//! that device is revoked.

use super::{
    Limits, blocking, devices, endorsements,
    fit::Watch,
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
    devices::{DeviceKind, Devices, NewDevice},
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
use std::{future::Future, sync::Arc, time::Duration};
use tokio::{
    sync::{Mutex, watch},
    time::sleep,
};
use yebisu_bell_core::{
    id::{DeviceId, HostId},
    record::Event,
};

/// Between two tries to write a removal down.
const AGAIN: Duration = Duration::from_secs(3);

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
    /// One at a time writes removals down.
    pub(super) removing: Mutex<()>,
}

/// What came of a removal. The rights of the devices are gone in any case.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Removal {
    /// Who was removed: the device, and the watches it had enrolled.
    pub devices: Vec<DeviceId>,
    /// Why the disk does not have all of it. This program goes on trying; until
    /// then see [`Devices::unfinished`].
    pub unfinished: Option<String>,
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
        let (kind, is_watch) = (new.kind.name().to_owned(), new.enrolled_by.is_some());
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
        if is_watch {
            // Its phone waits to hear of it.
            self.hub.stir();
        }
        Ok(device)
    }

    /// The watches that `phone` enrolled, for its questions: a watch reads through
    /// its phone, which has to know whom it may show them. Nothing for a watch.
    pub(super) fn watches_of(&self, phone: &DeviceId) -> Option<Vec<Watch>> {
        let all = self.devices.list();
        let asks = all.iter().find(|known| &known.device == phone)?;
        let own = all.iter().filter(|known| known.enrolled_by == Some(*phone));
        (asks.kind != DeviceKind::Watch).then(|| {
            own.map(|watch| Watch {
                device: watch.device,
                keys: watch.keys.clone(),
            })
            .collect()
        })
    }

    pub(super) async fn save(&self) -> Result<()> {
        let devices = Arc::clone(&self.devices);
        blocking(move || devices.save()).await
    }

    /// The device has no right left when this first waits. One whose removal is
    /// not finished can be removed once more.
    pub(super) async fn revoke(self: &Arc<Self>, device: &DeviceId) -> Result<Removal> {
        let known = self.devices.get(device);
        let is_watch = known.is_some_and(|known| known.enrolled_by.is_some());
        let mut gone = self.devices.forget(device);
        for device in &gone {
            self.places.forget(Guest::Device(*device));
        }
        if is_watch {
            // Its phone must not show it anything from now on.
            self.hub.stir();
        }
        if gone.is_empty() {
            let open = self.devices.unfinished().into_iter();
            gone.extend(open.map(|one| one.device).filter(|one| one == device));
        }
        if gone.is_empty() {
            return Err(Error::NotFound("device"));
        }
        let app = Arc::clone(self);
        let finished = Self::finish(async move { app.finish_removals().await }).await;
        Ok(Removal {
            devices: gone,
            unfinished: finished.err().map(|error| error.to_string()),
        })
    }

    /// Writes down what is missing of removals: the store without the devices,
    /// and their lines in the record. Either of them is enough for the next start.
    pub(super) async fn finish_removals(&self) -> Result<()> {
        let _one = self.removing.lock().await;
        let store = async {
            if self.devices.is_behind() {
                self.save().await?;
            }
            Ok(())
        };
        let record = async {
            let gone = self.devices.unnoted();
            if !gone.is_empty() {
                let line = |device: &DeviceId| Event::DeviceRevoked { device: *device };
                self.record.write(gone.iter().map(line).collect()).await?;
                self.devices.noted(&gone);
            }
            Ok(())
        };
        let (stored, noted) = tokio::join!(store, record);
        stored.and(noted)
    }

    /// Goes on with removals that a full disk left unfinished, also those of an
    /// earlier run.
    pub(super) async fn keep_finishing(&self) {
        let mut roster = self.devices.roster();
        loop {
            if self.devices.unfinished().is_empty() {
                if roster.changed().await.is_err() {
                    return;
                }
            } else if self.finish_removals().await.is_err() {
                sleep(AGAIN).await;
            }
        }
    }
}
