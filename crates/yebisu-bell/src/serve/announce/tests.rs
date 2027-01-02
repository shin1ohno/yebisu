#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;
use p256::ecdsa::SigningKey;
use yebisu_bell_core::trust::{DeviceKeys, PublicKey};

fn public(seed: u8) -> PublicKey {
    let key = SigningKey::from_slice(&[seed; 32]).unwrap();
    PublicKey::from_point(key.verifying_key().to_sec1_point(false).as_bytes()).unwrap()
}

fn device(seed: u8) -> Device {
    Device {
        device: DeviceId::from_bytes([seed; 16]),
        name: format!("iPhone {seed}"),
        kind: DeviceKind::Phone,
        keys: DeviceKeys {
            everyday: public(seed),
            presence: Some(public(seed + 100)),
        },
        seal: public(seed + 50),
        paired_ms: 1,
        last_contact_ms: None,
        push: None,
        enrolled_by: None,
        voucher: None,
        endorsements: Vec::new(),
    }
}

fn reason(health: &Health, devices: &[Device]) -> Option<String> {
    health.refused(devices)?.reason
}

/// One refusal in the morning must not stand in `status` all day.
#[test]
fn a_refusal_is_forgotten_once_apple_takes_such_a_push_again() {
    let (health, both) = (Health::default(), [device(1), device(2)]);
    let [one, two] = [both[0].device, both[1].device];
    let refused = |device, token, word: &str| PushNews::Refused {
        device,
        token,
        reason: Some(word.to_owned()),
    };
    let taken = |device, token| PushNews::TakenAgain { device, token };
    health.heard(refused(one, TokenKind::Alert, "first"), 10);
    health.heard(refused(two, TokenKind::Alert, "second"), 20);
    assert_eq!(reason(&health, &both).as_deref(), Some("second"));
    // The other device can need another key, and an activity another topic.
    health.heard(taken(two, TokenKind::Alert), 30);
    health.heard(taken(one, TokenKind::Activity), 30);
    assert_eq!(reason(&health, &both).as_deref(), Some("first"));
    health.heard(taken(one, TokenKind::Alert), 40);
    assert_eq!(health.refused(&both), None);
    // Nothing will ever be sent to a revoked device again.
    health.heard(refused(one, TokenKind::Alert, "third"), 50);
    assert_eq!(health.refused(&both[1..]), None);
    assert_eq!(health.refused(&both), None);
}
