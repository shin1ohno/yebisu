#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;
use crate::{clock::Clock, devices::DeviceKind};
use p256::ecdsa::SigningKey;
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
use yebisu_bell_core::trust::{DeviceKeys, sign};

mod age;
mod limits;
mod pairing;
mod session;

/// Any time will do; a high one shows that nothing counts from zero.
const T0: u64 = 1_700_000_000_000;
const HUB: HostId = HostId::from_bytes([7; 32]);
const DEVICE: DeviceId = DeviceId::from_bytes([1; 16]);

struct Hand(AtomicU64);

impl Clock for Hand {
    fn wall_ms(&self) -> u64 {
        T0 + self.0.load(Ordering::SeqCst)
    }

    fn mono_ms(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

/// A deterministic device key; `seed` must not be zero.
fn key(seed: u8) -> SigningKey {
    SigningKey::from_slice(&[seed; 32]).unwrap()
}

fn public(key: &SigningKey) -> PublicKey {
    PublicKey::from_point(key.verifying_key().to_sec1_point(false).as_bytes()).unwrap()
}

fn claimant(seed: u8) -> Claimant {
    Claimant {
        name: format!("iPhone {seed}"),
        kind: DeviceKind::Phone,
        keys: DeviceKeys {
            everyday: public(&key(seed)),
            presence: Some(public(&key(seed + 100))),
        },
        seal: public(&key(seed + 50)),
    }
}

struct Bench {
    auth: Auth,
    clock: Arc<Hand>,
    roster: watch::Sender<Arc<HashMap<DeviceId, DeviceKeys>>>,
}

fn bench() -> Bench {
    let clock = Arc::new(Hand(AtomicU64::new(0)));
    let paired = HashMap::from([(DEVICE, claimant(1).keys)]);
    let (roster, receiver) = watch::channel(Arc::new(paired));
    Bench {
        auth: Auth::new(HUB, receiver, clock.clone(), Limits::default()),
        clock,
        roster,
    }
}

fn client(last: u8) -> IpAddr {
    IpAddr::from([192, 168, 1, last])
}

impl Bench {
    fn sign_in(&self, address: u8) -> SignedIn {
        let challenge = self.auth.challenge(client(address), &DEVICE).unwrap();
        let signature = signature(&challenge, Purpose::SignIn, &key(1));
        self.auth.sign_in(&challenge.challenge, &signature).unwrap()
    }
}

fn signature(challenge: &Challenge, purpose: Purpose<'_>, key: &SigningKey) -> String {
    let nonce: [u8; SECRET] = decode(&challenge.nonce).unwrap();
    sign(key, &purpose.signed_bytes(&HUB, &DEVICE, &nonce))
}

#[test]
fn debug_output_shows_no_secret() {
    let bench = bench();
    let signed_in = bench.sign_in(1);
    assert!(!format!("{signed_in:?}").contains(&signed_in.token));
    assert!(!format!("{:?}", bench.auth).contains("nonce"));
    let code = PairingCode::new("https://10.0.0.1:7444", "TOKEN", "ab").unwrap();
    assert!(!format!("{code:?}").contains("TOKEN"));
    assert_eq!(code.link, "https://10.0.0.1:7444/pair#t=TOKEN&fp=ab");
}

#[test]
fn secrets_are_read_only_at_their_exact_length() {
    let secret = [5; SECRET];
    assert_eq!(decode::<SECRET>(&encode(&secret)), Some(secret));
    for wrong in [
        "",
        "AA",
        &encode(&[5; 31]),
        &encode(&[5; 33]),
        &"!".repeat(43),
    ] {
        assert_eq!(decode::<SECRET>(wrong), None);
    }
}

/// The three languages of this project build these bytes on their own.
#[test]
fn every_purpose_signs_other_bytes() {
    let nonce = [3; SECRET];
    let watch = claimant(2);
    let purposes = [
        Purpose::SignIn,
        Purpose::Elevate,
        Purpose::Watch {
            name: &watch.name,
            everyday: &watch.keys.everyday,
            seal: &watch.seal,
        },
    ];
    let [plain, elevate, enrol] =
        purposes.map(|purpose| purpose.signed_bytes(&HUB, &DEVICE, &nonce));
    let base = [
        b"yebisu-bell-session-v1\0".as_slice(),
        &[0, 0, 0, 32],
        &[7; 32],
        &[0, 0, 0, 16],
        &[1; 16],
        &[0, 0, 0, 32],
        &[3; 32],
    ]
    .concat();
    assert_eq!(plain, base);
    assert_eq!(
        elevate,
        [base.as_slice(), &[0, 0, 0, 7], b"elevate"].concat()
    );
    let watch_fields = [
        base.as_slice(),
        &[0, 0, 0, 5],
        b"watch",
        &[0, 0, 0, 8],
        b"iPhone 2",
        &[0, 0, 0, 65],
        &watch.keys.everyday.point(),
        &[0, 0, 0, 65],
        &watch.seal.point(),
    ]
    .concat();
    assert_eq!(enrol, watch_fields);
}
