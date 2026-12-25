//! What a device signs to open a session, and what a satellite signs to open
//! its link. Both sign a nonce the hub made for this one attempt, and the hub's
//! identifier, so a signature is worth nothing at another hub or a second time.

use crate::{
    Error, Result,
    framed::{self, Framed, LINK, SESSION},
    id::{DeviceId, HostId},
    trust::{DeviceKeys, PublicKey},
};

/// Bytes of a challenge. The hub draws them and accepts each challenge once.
pub const NONCE_LEN: usize = 32;

/// The identifier of the origin whose identity key this is.
pub fn host_id(identity: &PublicKey) -> HostId {
    HostId::from_bytes(framed::sha256(&identity.point()))
}

/// The bytes a device signs with its `everyday` key.
pub fn session_bytes(hub: &HostId, device: &DeviceId, nonce: &[u8; NONCE_LEN]) -> Vec<u8> {
    Framed::new(SESSION)
        .bytes(hub.as_bytes())
        .bytes(device.as_bytes())
        .bytes(nonce)
        .finish()
}

/// The bytes a satellite signs with its identity key.
pub fn link_bytes(hub: &HostId, satellite: &HostId, nonce: &[u8; NONCE_LEN]) -> Vec<u8> {
    Framed::new(LINK)
        .bytes(hub.as_bytes())
        .bytes(satellite.as_bytes())
        .bytes(nonce)
        .finish()
}

pub fn verify_session(
    hub: &HostId,
    device: &DeviceId,
    nonce: &[u8; NONCE_LEN],
    keys: &DeviceKeys,
    signature: &str,
) -> Result<()> {
    keys.everyday
        .verify(&session_bytes(hub, device, nonce), signature)
}

/// Checks a satellite's signature, and that `identity` is the key its
/// identifier stands for.
pub fn verify_link(
    hub: &HostId,
    satellite: &HostId,
    nonce: &[u8; NONCE_LEN],
    identity: &PublicKey,
    signature: &str,
) -> Result<()> {
    if host_id(identity) != *satellite {
        return Err(Error::Key);
    }
    identity.verify(&link_bytes(hub, satellite, nonce), signature)
}
