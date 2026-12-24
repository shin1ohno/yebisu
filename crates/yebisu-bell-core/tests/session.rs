//! Challenges: a signature opens one session at one hub, once.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use support::{Device, public, signing};
use yebisu_bell_core::{
    Error, framed,
    id::{DeviceId, HostId},
    receipt,
    session::{host_id, link_bytes, session_bytes, verify_link, verify_session},
    trust::sign,
};

const HUB: HostId = HostId::from_bytes([1; 32]);
const OTHER: HostId = HostId::from_bytes([2; 32]);
const NONCE: [u8; 32] = [7; 32];

#[test]
fn a_session_binds_hub_device_and_nonce() {
    let phone = Device::new("phone", true);
    let signature = sign(&phone.everyday, &session_bytes(&HUB, &phone.id, &NONCE));
    let verify = |hub, device, nonce, signature: &str| {
        verify_session(hub, device, nonce, &phone.keys, signature)
    };
    verify(&HUB, &phone.id, &NONCE, &signature).unwrap();
    let other = DeviceId::from_bytes([3; 16]);
    let refused = Err(Error::Signature);
    assert_eq!(verify(&OTHER, &phone.id, &NONCE, &signature), refused);
    assert_eq!(verify(&HUB, &other, &NONCE, &signature), refused);
    assert_eq!(verify(&HUB, &phone.id, &[8; 32], &signature), refused);
    let presence = sign(&phone.presence, &session_bytes(&HUB, &phone.id, &NONCE));
    assert_eq!(verify(&HUB, &phone.id, &NONCE, &presence), refused);
}

#[test]
fn a_link_binds_hub_satellite_and_nonce() {
    let identity = public("satellite");
    let satellite = host_id(&identity);
    assert_eq!(satellite.as_bytes(), &framed::sha256(&identity.point()));
    let signature = sign(&signing("satellite"), &link_bytes(&HUB, &satellite, &NONCE));
    verify_link(&HUB, &satellite, &NONCE, &identity, &signature).unwrap();
    assert_eq!(
        verify_link(&OTHER, &satellite, &NONCE, &identity, &signature),
        Err(Error::Signature)
    );
    assert_eq!(
        verify_link(&HUB, &satellite, &[8; 32], &identity, &signature),
        Err(Error::Signature)
    );
    // A key that is not the one behind the claimed identifier.
    let stolen_name = sign(&signing("other"), &link_bytes(&HUB, &satellite, &NONCE));
    assert_eq!(
        verify_link(&HUB, &satellite, &NONCE, &public("other"), &stolen_name),
        Err(Error::Key)
    );
}

#[test]
fn every_field_changes_the_bytes_and_no_purpose_stands_for_another() {
    let device = DeviceId::from_bytes([3; 16]);
    let all = [
        session_bytes(&HUB, &device, &NONCE),
        session_bytes(&OTHER, &device, &NONCE),
        session_bytes(&HUB, &DeviceId::from_bytes([4; 16]), &NONCE),
        session_bytes(&HUB, &device, &[8; 32]),
        link_bytes(&HUB, &OTHER, &NONCE),
        link_bytes(&OTHER, &HUB, &NONCE),
        link_bytes(&HUB, &OTHER, &[8; 32]),
        // The same three fields as a session, under another label.
        receipt::signed_bytes(&HUB, &device, &NONCE),
    ];
    for (index, bytes) in all.iter().enumerate() {
        assert!(!all[..index].contains(bytes), "{index}");
    }
}
