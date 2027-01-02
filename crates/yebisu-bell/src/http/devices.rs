//! Pairing, signing in, and what a device says about itself. Where the contract
//! leaves a body open, the shape is this one; `...` is base64url:
//!
//! ```text
//! POST /v1/pair/claim          > {"token":"...","name","kind","keys":{"everyday":"...","presence":"..."},"seal":"..."}
//!                              < {"v":1,"claim":"...","code":"123456","nonce":"...","expires_ms"}
//! GET  /v1/pair/claim/{claim}  < {"v":1,"state":"waiting"|"denied"|"expired"}
//!                              < {"v":1,"state":"approved","device","hub","addresses":["https://..."],"hosts":[{"host","name"}]}
//! POST /v1/session/challenge   > {"device"}
//!                              < {"v":1,"challenge":"...","nonce":"...","expires_ms"}
//! POST /v1/session             > {"challenge","signature":"..."}
//!                              < {"v":1,"token":"...","expires_ms","addresses":["https://..."]}
//! POST /v1/elevate             > {"challenge","signature":"..."}
//!                              < {"v":1,"until_ms","now_ms"}
//! PUT  /v1/push                > {"environment":"development"|"production","alert":"hex","activity_start":"hex","activity":"hex"}
//! POST /v1/devices/watch       > {"name","keys":{"everyday":"..."},"seal":"...","challenge","signature":"..."}
//!                              < like an approved claim, with the watch's own identifier
//! ```
//!
//! The signed bytes are in [`crate::auth::Purpose`], the six digits in
//! `auth::pairing`.

use super::{
    app::App,
    listener::Peer,
    places::Place,
    reply::{MAX_JSON, Refusal, Reply, json},
};
use crate::{
    auth::{ClaimState, Claimant, Session},
    devices::{DeviceKind, PushTokens},
};
use axum::{
    Extension,
    body::Body,
    extract::{Path, State},
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use yebisu_bell_core::{
    id::{DeviceId, HostId},
    text,
    trust::{DeviceKeys, PublicKey},
};

const MAX_DEVICE_NAME: usize = 64;

#[derive(Serialize)]
struct Done {
    v: u8,
    now_ms: u64,
}

pub(super) fn done(app: &App) -> Reply {
    json(
        &Done {
            v: 1,
            now_ms: app.clock.wall_ms(),
        },
        MAX_JSON,
    )
}

/// A name the owner reads in a list; the device chooses it, so it is cleaned.
fn device_name(name: &str) -> Result<String, Refusal> {
    let (name, _) = text::cut(&text::clean_line(name), MAX_DEVICE_NAME);
    if name.is_empty() {
        return Err(Refusal::MALFORMED);
    }
    Ok(name)
}

#[derive(Deserialize)]
struct ClaimBody {
    token: String,
    name: String,
    kind: DeviceKind,
    keys: DeviceKeys,
    seal: PublicKey,
}

/// `POST /v1/pair/claim`: the holder of a code asks to be paired.
pub(super) async fn claim(
    State(app): State<Arc<App>>,
    Extension(Peer(client)): Extension<Peer>,
    body: Body,
) -> Reply {
    let body: ClaimBody = app.json(body).await?;
    let claimant = Claimant {
        name: device_name(&body.name)?,
        kind: body.kind,
        keys: body.keys,
        seal: body.seal,
    };
    claimant.clone().into_device(None).check()?;
    let claim = app.auth.claim(client, &body.token, claimant)?;
    json(&Versioned { v: 1, body: claim }, MAX_JSON)
}

#[derive(Serialize)]
struct Versioned<T> {
    v: u8,
    #[serde(flatten)]
    body: T,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case", tag = "state")]
enum ClaimReply {
    Waiting,
    Approved(Welcome),
    Denied,
    Expired,
}

/// What a device needs to start using the hub.
#[derive(Serialize)]
struct Welcome {
    device: DeviceId,
    hub: HostId,
    addresses: Vec<String>,
    hosts: Vec<KnownHost>,
}

#[derive(Serialize)]
struct KnownHost {
    host: HostId,
    name: String,
}

fn welcome(app: &App, device: DeviceId) -> Welcome {
    let state = app.hub.state().borrow().clone();
    Welcome {
        device,
        hub: app.hub.host(),
        addresses: app.addresses.borrow().to_vec(),
        hosts: state
            .hosts
            .iter()
            .map(|host| KnownHost {
                host: host.host,
                name: host.name.clone(),
            })
            .collect(),
    }
}

/// `GET /v1/pair/claim/{claim}`: whether the person at the hub has decided.
pub(super) async fn claim_state(State(app): State<Arc<App>>, Path(claim): Path<String>) -> Reply {
    let body = match app.auth.claim_state(&claim)? {
        ClaimState::Waiting => ClaimReply::Waiting,
        ClaimState::Approved(device) if app.devices.get(&device).is_some() => {
            ClaimReply::Approved(welcome(&app, device))
        }
        // It was removed since, and a claim needs no session.
        ClaimState::Approved(_) => ClaimReply::Denied,
        ClaimState::Denied => ClaimReply::Denied,
        ClaimState::Expired => ClaimReply::Expired,
    };
    json(&Versioned { v: 1, body }, MAX_JSON)
}

#[derive(Deserialize)]
struct Who {
    device: DeviceId,
}

/// `POST /v1/session/challenge`
pub(super) async fn challenge(
    State(app): State<Arc<App>>,
    Extension(Peer(client)): Extension<Peer>,
    body: Body,
) -> Reply {
    let who: Who = app.json(body).await?;
    let body = app.auth.challenge(client, &who.device)?;
    json(&Versioned { v: 1, body }, MAX_JSON)
}

#[derive(Deserialize)]
struct Proof {
    challenge: String,
    signature: String,
}

#[derive(Serialize)]
struct SessionReply {
    v: u8,
    token: String,
    expires_ms: u64,
    /// They change with the network, and a device in the background can only
    /// use what it learned last.
    addresses: Vec<String>,
}

/// `POST /v1/session`
pub(super) async fn sign_in(
    State(app): State<Arc<App>>,
    Extension(place): Extension<Place>,
    body: Body,
) -> Reply {
    let proof: Proof = app.json(body).await?;
    let signed_in = app.auth.sign_in(&proof.challenge, &proof.signature)?;
    app.proved(&signed_in.device, &place);
    let addresses = app.addresses.borrow().to_vec();
    json(
        &SessionReply {
            v: 1,
            token: signed_in.token,
            expires_ms: signed_in.expires_ms,
            addresses,
        },
        MAX_JSON,
    )
}

#[derive(Serialize)]
struct Elevated {
    v: u8,
    until_ms: u64,
    now_ms: u64,
}

/// `POST /v1/elevate`: a proof of presence lets this session type into
/// terminals for five minutes.
pub(super) async fn elevate(State(app): State<Arc<App>>, session: Session, body: Body) -> Reply {
    let proof: Proof = app.json(body).await?;
    let until_ms = app
        .auth
        .elevate(&session, &proof.challenge, &proof.signature)?;
    json(
        &Elevated {
            v: 1,
            until_ms,
            now_ms: app.clock.wall_ms(),
        },
        MAX_JSON,
    )
}

/// `PUT /v1/push`: replaces the device's Apple tokens.
pub(super) async fn push(State(app): State<Arc<App>>, session: Session, body: Body) -> Reply {
    let work = async {
        let tokens: PushTokens = app.json(body).await?;
        app.devices
            .set_push(&session.device, tokens, app.clock.wall_ms())?;
        app.save().await?;
        done(&app)
    };
    app.guarded(&session, work).await
}

#[derive(Deserialize)]
struct WatchBody {
    name: String,
    keys: DeviceKeys,
    seal: PublicKey,
    challenge: String,
    signature: String,
}

/// `POST /v1/devices/watch`: a phone vouches for its watch with the presence
/// key. The keys in the request are covered by the signature.
pub(super) async fn enrol_watch(
    State(app): State<Arc<App>>,
    session: Session,
    body: Body,
) -> Reply {
    let work = async {
        let body: WatchBody = app.json(body).await?;
        // It cannot be cut like another name: the hub keeps it as it was signed,
        // and a few long ones would make its list too large to be read again.
        if body.name.len() > MAX_DEVICE_NAME {
            return Err(Refusal::MALFORMED);
        }
        let watch = Claimant {
            // Signed as it was sent, and cleaned only then.
            name: body.name,
            kind: DeviceKind::Watch,
            keys: body.keys,
            seal: body.seal,
        };
        let voucher = app
            .auth
            .vouch(&session, &body.challenge, &body.signature, &watch)?;
        let watch = Claimant {
            name: device_name(&watch.name)?,
            ..watch
        };
        let mut new = watch.into_device(Some(session.device));
        new.voucher = Some(voucher);
        let device = app.store(new).await?;
        json(
            &Versioned {
                v: 1,
                body: welcome(&app, device),
            },
            MAX_JSON,
        )
    };
    app.guarded(&session, work).await
}

/// `DELETE /v1/devices/self`. Not guarded: the end of the session is its reply.
/// A full disk is none of the device's business; the hub goes on with that.
pub(super) async fn unpair(State(app): State<Arc<App>>, session: Session) -> Reply {
    app.revoke(&session.device).await?;
    done(&app)
}
