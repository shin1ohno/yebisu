//! Bytes sealed to one device's P-256 key, so Apple relays what it cannot read.
//!
//! Copied from the pinned fork's `crates/sheprd-apns/src/seal.rs` (see
//! PROVENANCE.tsv) so that this crate stays free of its network stack; the
//! layout is unchanged and the fork's own fixture still opens here. Changes:
//! the caller passes the randomness, and the info strings are yebisu's.
//!
//! `sealed = ephemeral point (65) || nonce (12) || AES-256-GCM(text) || tag`,
//! keyed by `HKDF-SHA256(salt: ephemeral || device, ikm: ECDH, info)` with
//! `info` as the associated data.

use crate::{Error, Result, framed};
use aes_gcm::{Aes256Gcm, KeyInit as _, aead::Aead as _, aead::Payload};
use hkdf::Hkdf;
use p256::{
    PublicKey, SecretKey,
    ecdh::{SharedSecret, diffie_hellman},
    elliptic_curve::zeroize::Zeroizing,
};
use sha2::Sha256;

/// Names an alert in the key derivation and the associated data.
pub const ALERT: &[u8] = b"yebisu-bell-alert-v1";
/// Names the state of a Live Activity.
pub const ACTIVITY: &[u8] = b"yebisu-bell-activity-v1";
const POINT_LEN: usize = 65;
const NONCE_LEN: usize = 12;
/// What sealing adds, before base64url.
pub const OVERHEAD: usize = POINT_LEN + NONCE_LEN + 16;
/// Random bytes one [`seal`] needs. They must be fresh for every call.
pub const RANDOM_LEN: usize = 32 + NONCE_LEN;

/// Seals `plaintext` to `device`. `random` is used once and never again.
pub fn seal(
    device: &PublicKey,
    plaintext: &[u8],
    info: &[u8],
    random: &[u8; RANDOM_LEN],
) -> Result<Vec<u8>> {
    let (scalar, nonce) = random.split_at(32);
    let nonce: &[u8; NONCE_LEN] = nonce.try_into().map_err(|_| Error::Seal)?;
    // 32 random bytes are a valid scalar but for odds of about 2^-32; hashing
    // gives the next candidate without asking the caller again.
    let mut candidate = Zeroizing::new([0; 32]);
    candidate.copy_from_slice(scalar);
    for _ in 0..4 {
        if let Ok(ephemeral) = SecretKey::from_slice(candidate.as_slice()) {
            return seal_with(device, plaintext, info, &ephemeral, nonce);
        }
        *candidate = framed::sha256(candidate.as_slice());
    }
    Err(Error::Seal)
}

/// Seals with the given one-time key and nonce; only [`seal`] and the shared
/// test vectors call it.
pub fn seal_with(
    device: &PublicKey,
    plaintext: &[u8],
    info: &[u8],
    ephemeral: &SecretKey,
    nonce: &[u8; NONCE_LEN],
) -> Result<Vec<u8>> {
    let ephemeral_point = ephemeral.public_key().to_sec1_bytes();
    let shared = ephemeral.diffie_hellman(device);
    let cipher =
        cipher(&shared, &ephemeral_point, &device.to_sec1_bytes(), info).ok_or(Error::Seal)?;
    let ciphertext = cipher
        .encrypt(
            nonce.into(),
            Payload {
                msg: plaintext,
                aad: info,
            },
        )
        .map_err(|_| Error::Seal)?;
    let mut sealed = Vec::with_capacity(POINT_LEN + NONCE_LEN + ciphertext.len());
    sealed.extend_from_slice(&ephemeral_point);
    sealed.extend_from_slice(nonce);
    sealed.extend_from_slice(&ciphertext);
    Ok(sealed)
}

/// Opens what [`seal`] sealed to `key`'s public half under `info`.
pub fn open(key: &SecretKey, sealed: &[u8], info: &[u8]) -> Result<Vec<u8>> {
    let (point, rest) = sealed.split_at_checked(POINT_LEN).ok_or(Error::Open)?;
    let (nonce, ciphertext) = rest.split_at_checked(NONCE_LEN).ok_or(Error::Open)?;
    let nonce: &[u8; NONCE_LEN] = nonce.try_into().map_err(|_| Error::Open)?;
    let ephemeral = PublicKey::from_sec1_bytes(point).map_err(|_| Error::Open)?;
    let shared = diffie_hellman(key.to_nonzero_scalar(), ephemeral.as_affine());
    let cipher =
        cipher(&shared, point, &key.public_key().to_sec1_bytes(), info).ok_or(Error::Open)?;
    cipher
        .decrypt(
            nonce.into(),
            Payload {
                msg: ciphertext,
                aad: info,
            },
        )
        .map_err(|_| Error::Open)
}

fn cipher(
    shared: &SharedSecret,
    ephemeral_point: &[u8],
    recipient_point: &[u8],
    info: &[u8],
) -> Option<Aes256Gcm> {
    let mut salt = Vec::with_capacity(2 * POINT_LEN);
    salt.extend_from_slice(ephemeral_point);
    salt.extend_from_slice(recipient_point);
    let mut key = Zeroizing::new([0; 32]);
    Hkdf::<Sha256>::new(Some(&salt), shared.raw_secret_bytes())
        .expand(info, key.as_mut_slice())
        .ok()?;
    Aes256Gcm::new_from_slice(key.as_slice()).ok()
}
