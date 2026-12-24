//! Keys and signatures: one key per level, and no second reading of a key.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use p256::ecdsa::Signature;
use support::{Device, public, secret, signing};
use yebisu_bell_core::{
    Error,
    trust::{
        DeviceKeys,
        Level::{Locked, Presence, Unlocked},
        PublicKey, sign,
    },
};

#[test]
fn levels_are_ordered_and_named() {
    assert!(Locked < Unlocked && Unlocked < Presence);
    for (level, name) in [
        (Locked, "locked"),
        (Unlocked, "unlocked"),
        (Presence, "presence"),
    ] {
        assert_eq!(level.name(), name);
        assert_eq!(serde_json::to_value(level).unwrap(), name);
    }
}

#[test]
fn a_key_is_the_uncompressed_point_and_nothing_else() {
    let key = public("a");
    let point = key.point();
    assert_eq!((point.len(), point[0]), (65, 4));
    assert_eq!(PublicKey::parse(&key.encoded()).unwrap(), key);

    let mut off_curve = point.clone();
    off_curve[64] ^= 1;
    let mut hybrid = point.clone();
    hybrid[0] = 6;
    let compressed = [&[2][..], &point[1..33]].concat();
    for bad in [
        &off_curve[..],
        &hybrid,
        &compressed,
        &[],
        &[0],
        &[0; 65],
        &[4; 65],
        &point[..64],
        &[&point[..], &[0]].concat(),
    ] {
        assert_eq!(PublicKey::from_point(bad), Err(Error::Key));
    }
    // Padding and the other alphabet would be second spellings.
    for bad in [
        format!("{}=", key.encoded()),
        "+/".repeat(43),
        String::new(),
    ] {
        assert_eq!(PublicKey::parse(&bad), Err(Error::Key));
    }
}

#[test]
fn a_signature_binds_the_key_and_the_message() {
    let signature = sign(&signing("a"), b"message");
    assert_eq!(URL_SAFE_NO_PAD.decode(&signature).unwrap().len(), 64);
    public("a").verify(b"message", &signature).unwrap();
    assert_eq!(
        public("a").verify(b"massage", &signature),
        Err(Error::Signature)
    );
    assert_eq!(
        public("b").verify(b"message", &signature),
        Err(Error::Signature)
    );
}

#[test]
fn other_forms_of_a_signature_are_refused() {
    let signature = sign(&signing("a"), b"message");
    let bytes = URL_SAFE_NO_PAD.decode(&signature).unwrap();
    let parsed = Signature::from_slice(&bytes).unwrap();
    let der = URL_SAFE_NO_PAD.encode(parsed.to_der().as_bytes());
    let zero = URL_SAFE_NO_PAD.encode([0; 64]);
    let full = URL_SAFE_NO_PAD.encode([0xff; 64]);
    let short = URL_SAFE_NO_PAD.encode(&bytes[..63]);
    let swapped = URL_SAFE_NO_PAD.encode([&bytes[32..], &bytes[..32]].concat());
    for bad in [&der, &zero, &full, &short, &swapped, ""] {
        assert_eq!(
            public("a").verify(b"message", bad),
            Err(Error::Signature),
            "{bad}"
        );
    }
    for bad in [
        format!("{signature}="),
        format!(" {signature}"),
        "é".to_owned(),
    ] {
        assert_eq!(
            public("a").verify(b"message", &bad),
            Err(Error::Encoding("signature"))
        );
    }
}

#[test]
fn each_level_has_its_key() {
    let phone = Device::new("phone", true);
    assert_eq!(phone.keys.key(Locked), Some(&phone.keys.everyday));
    assert_eq!(phone.keys.key(Unlocked), Some(&phone.keys.everyday));
    assert_eq!(phone.keys.key(Presence), phone.keys.presence.as_ref());
    assert_eq!(Device::new("watch", false).keys.key(Presence), None);
    phone.keys.check().unwrap();
}

/// Regression: a device that names its everyday key a second time as its
/// presence key could answer dangerous questions from a locked pocket, if
/// whoever paired it forgot `check`.
#[test]
fn the_everyday_key_never_speaks_for_presence() {
    let keys = DeviceKeys {
        everyday: public("a"),
        presence: Some(public("a")),
    };
    assert_eq!(keys.check(), Err(Error::Shape("device keys")));
    assert_eq!(keys.key(Presence), None);
}

#[test]
fn keys_have_their_json_form() {
    let watch = Device::new("watch", false).keys;
    let json = serde_json::to_string(&watch).unwrap();
    assert_eq!(
        json,
        format!(r#"{{"everyday":"{}"}}"#, watch.everyday.encoded())
    );
    assert_eq!(serde_json::from_str::<DeviceKeys>(&json).unwrap(), watch);
    assert!(serde_json::from_str::<DeviceKeys>(r#"{"everyday":"AAAA"}"#).is_err());
}

#[test]
fn a_sealing_key_is_the_same_point() {
    assert_eq!(public("a").for_sealing(), secret("a").public_key());
}
