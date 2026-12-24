//! Sealing: only the device, only for its purpose, only unchanged.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use p256::{PublicKey, SecretKey};
use serde_json::Value;
use support::{Random, secret};
use yebisu_bell_core::{
    Error,
    seal::{ACTIVITY, ALERT, OVERHEAD, RANDOM_LEN, open, seal, seal_with},
};

/// The pinned fork's own fixture, which its phone app opens (PROVENANCE.tsv).
const FORK: &str = include_str!("../fixtures/fork/seal.json");

fn bytes(value: &Value, field: &str) -> Vec<u8> {
    URL_SAFE_NO_PAD
        .decode(value[field].as_str().unwrap())
        .unwrap()
}

#[test]
fn the_forks_fixture_has_the_same_bytes_here() {
    let fork: Value = serde_json::from_str(FORK).unwrap();
    let device = SecretKey::from_slice(&bytes(&fork, "device_private_key")).unwrap();
    let public = PublicKey::from_sec1_bytes(&bytes(&fork, "device_public_key")).unwrap();
    let ephemeral = SecretKey::from_slice(&bytes(&fork, "ephemeral_private_key")).unwrap();
    let nonce = bytes(&fork, "nonce").try_into().unwrap();
    let plaintext = fork["plaintext"].as_str().unwrap().as_bytes();
    let info = b"herdr-remote-notify-v1";

    let sealed = seal_with(&public, plaintext, info, &ephemeral, &nonce).unwrap();
    assert_eq!(sealed, bytes(&fork, "sealed"));
    assert_eq!(open(&device, &sealed, info).unwrap(), plaintext);
    assert_eq!(open(&device, &sealed, ALERT), Err(Error::Open));
}

#[test]
fn every_length_opens_and_grows_by_the_overhead() {
    let device = secret("device");
    let mut random = Random::new(3);
    for length in [0, 1, 15, 16, 17, 2_800] {
        let plaintext = vec![0x61; length];
        let sealed = seal(&device.public_key(), &plaintext, ALERT, &random.bytes()).unwrap();
        assert_eq!(sealed.len(), length + OVERHEAD);
        assert_eq!(open(&device, &sealed, ALERT).unwrap(), plaintext);
    }
}

#[test]
fn another_key_or_purpose_does_not_open_it() {
    let sealed = seal(&secret("a").public_key(), b"text", ALERT, &[5; RANDOM_LEN]).unwrap();
    assert_eq!(open(&secret("a"), &sealed, ALERT).unwrap(), b"text");
    assert_eq!(open(&secret("a"), &sealed, ACTIVITY), Err(Error::Open));
    assert_eq!(open(&secret("b"), &sealed, ALERT), Err(Error::Open));
}

#[test]
fn any_changed_or_missing_byte_is_noticed() {
    let device = secret("a");
    let sealed = seal(&device.public_key(), b"text", ALERT, &[5; RANDOM_LEN]).unwrap();
    for at in 0..sealed.len() {
        let mut changed = sealed.clone();
        changed[at] ^= 1;
        assert_eq!(open(&device, &changed, ALERT), Err(Error::Open), "{at}");
        assert_eq!(
            open(&device, &sealed[..at], ALERT),
            Err(Error::Open),
            "{at}"
        );
    }
    let longer = [&sealed[..], &[0]].concat();
    assert_eq!(open(&device, &longer, ALERT), Err(Error::Open));
}

/// Zero and numbers above the order of the curve are no private keys; the
/// sealing still works and does not fall back to a known key.
#[test]
fn random_bytes_that_are_no_key_still_seal() {
    let device = secret("a");
    let mut points = Vec::new();
    for scalar in [[0; 32], [0xff; 32]] {
        let mut random = [1; RANDOM_LEN];
        random[..32].copy_from_slice(&scalar);
        let sealed = seal(&device.public_key(), b"text", ALERT, &random).unwrap();
        assert_eq!(open(&device, &sealed, ALERT).unwrap(), b"text");
        points.push(sealed[..65].to_vec());
    }
    assert_ne!(points[0], points[1]);
}

#[test]
fn fresh_randomness_gives_other_bytes() {
    let device = secret("a").public_key();
    let mut random = Random::new(9);
    let one = seal(&device, b"text", ALERT, &random.bytes()).unwrap();
    let two = seal(&device, b"text", ALERT, &random.bytes()).unwrap();
    assert_ne!(one[..65], two[..65]);
    assert_ne!(one[65..77], two[65..77]);
    assert_ne!(one[77..], two[77..]);
}
