//! Written by the independent review: rights that are measured in minutes on a
//! host that sleeps. The test marked `finding` shows a defect and fails today.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod http_support;

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use http_support::{
    HOST,
    device::{key, public},
};
use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
use tokio::sync::watch;
use yebisu_bell::{
    auth::{Auth, Limits, Purpose, Session},
    clock::Clock,
};
use yebisu_bell_core::{
    id::DeviceId,
    trust::{DeviceKeys, sign},
};

const DEVICE: DeviceId = DeviceId::from_bytes([1; 16]);
const START: u64 = 1_798_104_297_000;

/// The monotonic clock stands still while the host sleeps: `Instant` excludes
/// that time on macOS (`CLOCK_UPTIME_RAW`) and on Linux (`CLOCK_MONOTONIC`).
#[derive(Default)]
struct Sleeper {
    awake_ms: AtomicU64,
    asleep_ms: AtomicU64,
}

impl Clock for Sleeper {
    fn wall_ms(&self) -> u64 {
        START + self.mono_ms() + self.asleep_ms.load(Ordering::SeqCst)
    }

    fn mono_ms(&self) -> u64 {
        self.awake_ms.load(Ordering::SeqCst)
    }
}

/// Starts a session and lets it type. Returns until when, as the device is told.
fn elevated(auth: &Auth) -> (Session, u64) {
    let client = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let prove = |purpose: Purpose<'_>, role| {
        let challenge = auth.challenge(client, &DEVICE).unwrap();
        let nonce = URL_SAFE_NO_PAD.decode(&challenge.nonce).unwrap();
        let signed = purpose.signed_bytes(&HOST, &DEVICE, &nonce);
        (challenge.challenge, sign(&key(1, role), &signed))
    };
    let (challenge, signature) = prove(Purpose::SignIn, 1);
    let token = auth.sign_in(&challenge, &signature).unwrap().token;
    let session = auth.session(&token).unwrap();
    let (challenge, signature) = prove(Purpose::Elevate, 2);
    let until = auth.elevate(&session, &challenge, &signature).unwrap();
    (session, until)
}

#[test]
#[ignore = "finding: a proof of presence outlives the time told to the device when the hub sleeps"]
fn presence_does_not_last_through_a_night_of_sleep() {
    let clock = Arc::new(Sleeper::default());
    let keys = DeviceKeys {
        everyday: public(&key(1, 1)),
        presence: Some(public(&key(1, 2))),
    };
    let (_sender, roster) = watch::channel(Arc::new(HashMap::from([(DEVICE, keys)])));
    let auth = Auth::new(HOST, roster, clock.clone(), Limits::default());
    let (session, until) = elevated(&auth);
    assert_eq!(until, START + 5 * 60 * 1_000);
    assert!(auth.is_elevated(&session));
    clock.asleep_ms.store(8 * 60 * 60 * 1_000, Ordering::SeqCst);
    clock.awake_ms.store(1_000, Ordering::SeqCst);
    assert!(clock.wall_ms() > until);
    assert!(!auth.is_elevated(&session));
}
