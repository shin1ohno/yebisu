//! The bytes of the contract against values from another library, see
//! vectors.py.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::Value;
use yebisu_bell_trial::pairing::six_digits;
use yebisu_bell_trial::wire::answer::Answer;
use yebisu_bell_trial::wire::card::{Card, collapse_id};
use yebisu_bell_trial::wire::frame::{b64, from_uuid, hex, sha256, unb64, unhex, uuid};
use yebisu_bell_trial::wire::keys::{Key, verify};
use yebisu_bell_trial::wire::receipt::signed_bytes;
use yebisu_bell_trial::wire::seal::{ACTIVITY, ALERT, open, seal};

fn vectors() -> Value {
    serde_json::from_str(include_str!("vectors.json")).unwrap()
}

fn text<'a>(vectors: &'a Value, name: &str) -> &'a str {
    vectors[name].as_str().unwrap()
}

fn key(vectors: &Value, name: &str) -> Key {
    Key::from_bytes(&unhex::<32>(text(vectors, name)).unwrap()).unwrap()
}

#[test]
fn card_digest() {
    let mut card: Card = serde_json::from_value(vectors()["card"].clone()).unwrap();
    assert!(card.is_genuine());
    card.parts[0].choices[0].need = "locked".to_owned();
    assert!(!card.is_genuine());
}

#[test]
fn every_field_of_a_card_counts() {
    let card = vectors()["card"].clone();
    let genuine: Card = serde_json::from_value(card.clone()).unwrap();
    for (name, value) in card.as_object().unwrap() {
        if name == "v" || name == "digest" {
            // `v` is not part of the digest; a changed digest is no longer it.
            continue;
        }
        let changed = match value {
            Value::String(text) if text.len() >= 32 => {
                Value::String(format!("{}{}", &text[2..], "00"))
            }
            Value::String(text) => Value::String(format!("{text}x")),
            Value::Number(number) => Value::from(number.as_u64().unwrap() + 1),
            Value::Bool(flag) => Value::Bool(!flag),
            Value::Array(parts) => Value::Array(parts[..1].to_vec()),
            _ => unreachable!("{name}"),
        };
        let mut other = card.clone();
        other[name] = changed;
        let other: Card = serde_json::from_value(other).unwrap();
        assert_ne!(other.computed_digest(), genuine.computed_digest(), "{name}");
    }
}

#[test]
fn answer_signature() {
    let vectors = vectors();
    let answer: Answer = serde_json::from_value(vectors["answer"].clone()).unwrap();
    let message = answer.signed_bytes().unwrap();
    assert_eq!(
        hex(&sha256(&message)),
        text(&vectors, "answer_message_sha256")
    );
    let public = unb64(text(&vectors, "everyday_public")).unwrap();
    assert_eq!(key(&vectors, "everyday_secret").public(), public);
    let signature = unb64(&answer.signature).unwrap();
    assert!(verify(&public, &message, &signature));
    assert!(!verify(&public, &message[1..], &signature));
}

#[test]
fn both_forms_of_a_signature() {
    let key = Key::new().unwrap();
    let (one, other) = (key.sign(b"text"), key.sign_mirrored(b"text").unwrap());
    assert_ne!(one, other);
    assert!(verify(&key.public(), b"text", &one));
    assert!(verify(&key.public(), b"text", &other));
}

#[test]
fn receipt_signature() {
    let vectors = vectors();
    let answer: Answer = serde_json::from_value(vectors["answer"].clone()).unwrap();
    let message = signed_bytes(
        &unhex(&answer.host).unwrap(),
        &unhex(&answer.device).unwrap(),
        text(&vectors, "receipts").as_bytes(),
    );
    let public = unb64(text(&vectors, "everyday_public")).unwrap();
    let signature = unb64(text(&vectors, "receipt_signature")).unwrap();
    assert!(verify(&public, &message, &signature));
}

#[test]
fn sealed_alert() {
    let vectors = vectors();
    let sealing = key(&vectors, "sealing_secret");
    let mut sealed = unb64(text(&vectors, "sealed")).unwrap();
    let plain = text(&vectors, "plain").as_bytes();
    assert_eq!(open(&sealing, ALERT, &sealed).unwrap(), plain);
    assert_eq!(open(&sealing, ACTIVITY, &sealed), None);
    assert_eq!(open(&Key::new().unwrap(), ALERT, &sealed), None);
    assert_eq!(open(&sealing, ALERT, &sealed[..76]), None);
    *sealed.last_mut().unwrap() ^= 1;
    assert_eq!(open(&sealing, ALERT, &sealed), None);
    let own = seal(&sealing.public(), ALERT, plain).unwrap();
    assert_eq!(open(&sealing, ALERT, &own).unwrap(), plain);
}

#[test]
fn identifiers() {
    let vectors = vectors();
    let card: Card = serde_json::from_value(vectors["card"].clone()).unwrap();
    let id = unhex::<16>(&card.question).unwrap();
    assert_eq!(collapse_id(&id), text(&vectors, "collapse"));
    assert_eq!(from_uuid(&uuid(&id)), Some(id));
    assert_eq!(uuid(&id), "0f0f0f0f-0f0f-0f0f-0f0f-0f0f0f0f0f0f");
    for wrong in [
        "",
        "0f",
        "0F0F0F0F0F0F0F0F0F0F0F0F0F0F0F0F",
        "zz0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f",
    ] {
        assert_eq!(unhex::<16>(wrong), None, "{wrong}");
    }
    assert_eq!(from_uuid("0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f"), None);
    assert_eq!(unb64(&b64(&id)), Some(id.to_vec()));
    // The contract allows no padding.
    assert_eq!(unb64("AA=="), None);
}

/// The examples of docs/bell-api.md.
#[test]
fn six_digits_of_a_pairing() {
    let public = |byte| Key::from_bytes(&[byte; 32]).unwrap().public();
    let (token, nonce) = ([9; 32], [8; 32]);
    let phone = [public(1), public(2), public(3)];
    assert_eq!(six_digits(&token, &phone, &nonce), "256274");
    let watch = [public(1), Vec::new(), public(3)];
    assert_eq!(six_digits(&token, &watch, &nonce), "909282");
}
