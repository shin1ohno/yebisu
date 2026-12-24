use aes_gcm::aead::{Aead as _, KeyInit as _, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use hkdf::Hkdf;
use p256::PublicKey;
use sha2::Sha256;

use super::keys::{Key, random};
use crate::{Error, Result};

pub const ALERT: &str = "yebisu-bell-alert-v1";
pub const ACTIVITY: &str = "yebisu-bell-activity-v1";

const POINT: usize = 65;
const NONCE: usize = 12;

fn cipher(ephemeral: &[u8], device: &[u8], shared: &[u8], info: &str) -> Result<Aes256Gcm> {
    let salt = [ephemeral, device].concat();
    let mut key = [0; 32];
    Hkdf::<Sha256>::new(Some(&salt), shared)
        .expand(info.as_bytes(), &mut key)
        .map_err(|_| Error::Crypto("key derivation"))?;
    Aes256Gcm::new_from_slice(&key).map_err(|_| Error::Crypto("cipher key"))
}

/// `E(65) || nonce(12) || ciphertext || tag`, for the public key of a device.
pub fn seal(device: &[u8], info: &str, plain: &[u8]) -> Result<Vec<u8>> {
    let public =
        PublicKey::from_sec1_bytes(device).map_err(|_| Error::Crypto("not a public key"))?;
    let ephemeral = Key::new()?;
    let point = ephemeral.public();
    let shared = ephemeral.secret().diffie_hellman(&public);
    let nonce: [u8; NONCE] = random()?;
    let sealed = cipher(&point, device, shared.raw_secret_bytes(), info)?
        .encrypt(
            &Nonce::from(nonce),
            Payload {
                msg: plain,
                aad: info.as_bytes(),
            },
        )
        .map_err(|_| Error::Crypto("sealing"))?;
    Ok([point.as_slice(), &nonce, &sealed].concat())
}

/// `None` for everything that was not sealed for this key and purpose.
pub fn open(key: &Key, info: &str, sealed: &[u8]) -> Option<Vec<u8>> {
    let (point, rest) = sealed.split_at_checked(POINT)?;
    let (nonce, body) = rest.split_at_checked(NONCE)?;
    let nonce: [u8; NONCE] = nonce.try_into().ok()?;
    let shared = key
        .secret()
        .diffie_hellman(&PublicKey::from_sec1_bytes(point).ok()?);
    cipher(point, &key.public(), shared.raw_secret_bytes(), info)
        .ok()?
        .decrypt(
            &Nonce::from(nonce),
            Payload {
                msg: body,
                aad: info.as_bytes(),
            },
        )
        .ok()
}
