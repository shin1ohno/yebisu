//! New devices that linked hosts do not accept yet, and the signature with which
//! a known one vouches for them. This hub cannot make such a signature.
//!
//! ```text
//! GET  /v1/endorsements  < {"v":1,"now_ms","devices":[{"device","name","kind","keys":{"everyday":"...","presence":"..."},
//!                          "seal":"...","paired_ms","hosts":["mini"]}]}
//! POST /v1/endorse       > {"device","signature":"..."}
//!                        < {"v":1,"now_ms"}
//! ```

use super::{
    app::App,
    devices::done,
    reply::{MAX_JSON, Reply, json},
};
use crate::{
    auth::Session,
    devices::{Device, DeviceKind},
};
use axum::{body::Body, extract::State};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use yebisu_bell_core::{
    id::DeviceId,
    trust::{DeviceKeys, PublicKey},
};

/// Hosts named with one device, so that the reply always fits.
const MAX_NAMED: usize = 16;

#[derive(Serialize)]
struct WaitingReply {
    v: u8,
    now_ms: u64,
    devices: Vec<Waiting>,
}

#[derive(Serialize)]
struct Waiting {
    device: DeviceId,
    name: String,
    kind: DeviceKind,
    keys: DeviceKeys,
    seal: PublicKey,
    paired_ms: u64,
    hosts: Vec<String>,
}

/// `GET /v1/endorsements`: the devices for which this one's word would count.
pub(super) async fn waiting(State(app): State<Arc<App>>, session: Session) -> Reply {
    let work = async {
        let devices = app.devices.list();
        let asking = devices.iter().find(|one| one.device == session.device);
        let waiting = asking.map_or_else(Vec::new, |asking| waiting_for(&app, &devices, asking));
        let reply = WaitingReply {
            v: 1,
            now_ms: app.clock.wall_ms(),
            devices: waiting,
        };
        json(&reply, MAX_JSON)
    };
    app.guarded(&session, work).await
}

fn waiting_for(app: &App, devices: &[Device], asking: &Device) -> Vec<Waiting> {
    if asking.keys.presence.is_none() {
        return Vec::new();
    }
    // A host that does not know the asking device would not take its word either.
    let mut hosts = app.hub.refusing();
    hosts.retain(|host| !host.devices.contains(&asking.device));
    let waits = |one: &Device| {
        let names = hosts.iter().filter(|host| {
            let refused = |device: &DeviceId| host.devices.contains(device);
            // The watch of a phone that waits is accepted together with it.
            refused(&one.device) && !one.enrolled_by.as_ref().is_some_and(refused)
        });
        let names = names.map(|host| host.name.clone()).take(MAX_NAMED);
        names.collect::<Vec<_>>()
    };
    let others = devices.iter().filter(|one| one.device != asking.device);
    // Every open app asks this again and again, and nearly always nobody waits. So
    // that is looked at first, before any signature.
    let waiting = others
        .map(|one| (one, waits(one)))
        .filter(|(_, hosts)| !hosts.is_empty());
    // One signature is for all hosts, so nobody is asked for a second one.
    let unsigned = waiting.filter(|(one, _)| !one.is_endorsed(&app.hub.host(), asking));
    let listed = unsigned.map(|(one, hosts)| Waiting {
        device: one.device,
        name: one.name.clone(),
        kind: one.kind,
        keys: one.keys.clone(),
        seal: one.seal.clone(),
        paired_ms: one.paired_ms,
        hosts,
    });
    listed.collect()
}

#[derive(Deserialize)]
struct Endorse {
    device: DeviceId,
    signature: String,
}

/// `POST /v1/endorse`: the signature goes to every linked host at once.
pub(super) async fn endorse(State(app): State<Arc<App>>, session: Session, body: Body) -> Reply {
    let work = async {
        let body: Endorse = app.json(body).await?;
        app.devices.endorse(
            &app.hub.host(),
            &session.device,
            &body.device,
            body.signature,
        )?;
        app.save().await?;
        done(&app)
    };
    app.guarded(&session, work).await
}
