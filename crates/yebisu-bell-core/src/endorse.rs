//! How one of the owner's devices vouches for another. A satellite does not take
//! its hub's word for a new device: a device that it knows signs the new one's
//! keys with its presence key, and the hub only carries the signature
//! (docs/bell-contract.md, "Hub and satellites").

use crate::{
    Result,
    framed::{ENDORSE, Framed},
    id::{DeviceId, HostId},
    trust::{DeviceKeys, PublicKey},
};

fn add(framed: Framed, keys: &DeviceKeys, seal: &PublicKey) -> Framed {
    let presence = keys.presence.as_ref().map(PublicKey::point);
    framed
        .bytes(&keys.everyday.point())
        .bytes(&presence.unwrap_or_default())
        .bytes(&seal.point())
}

/// What a known device signs with its `presence` key for the new `device`.
pub fn endorse_bytes(
    hub: &HostId,
    device: &DeviceId,
    keys: &DeviceKeys,
    seal: &PublicKey,
) -> Vec<u8> {
    let framed = Framed::new(ENDORSE)
        .bytes(hub.as_bytes())
        .bytes(device.as_bytes());
    add(framed, keys, seal).finish()
}

/// Checks the signature of the device whose `presence` key this is.
pub fn verify_endorsement(
    presence: &PublicKey,
    signature: &str,
    hub: &HostId,
    device: &DeviceId,
    keys: &DeviceKeys,
    seal: &PublicKey,
) -> Result<()> {
    presence.verify(&endorse_bytes(hub, device, keys, seal), signature)
}

/// Sixteen digits that a person compares between the new device and wherever it
/// is let in: `1299 5AF0 33A9 30D4`. A hub that lists a key of its own would have
/// to find one with the same digits, which takes 2^64 tries. The identifier is
/// not among them, because a hub could try identifiers much faster than keys.
pub fn digits(hub: &HostId, keys: &DeviceKeys, seal: &PublicKey) -> String {
    let hash = add(Framed::new(ENDORSE).bytes(hub.as_bytes()), keys, seal).sha256();
    let four = |two: &[u8]| two.iter().map(|byte| format!("{byte:02X}")).collect();
    let groups: Vec<String> = hash[..8].chunks(2).map(four).collect();
    groups.join(" ")
}
