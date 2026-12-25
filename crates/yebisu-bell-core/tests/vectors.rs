//! Bytes that three languages must agree on. The Swift package, the test page
//! and the test runner read the same files in `fixtures/vectors`.
//!
//! After an intended change of the contract, write them again with
//! `BELL_WRITE_VECTORS=1 cargo test -p yebisu-bell-core --test vectors`
//! and read the difference before committing it.
//!
//! Signatures here are deterministic (RFC 6979). Apple's are not, so a device
//! reproduces the framed bytes and verifies the signature.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use p256::SecretKey;
use serde_json::{Value, json};
use std::{fs, path::PathBuf};
use support::{
    Device, answer, approval, choice, host, part,
    push::{NOW_MS, hosts, options},
    question, request, secret, signing, two_parts,
};
use yebisu_bell_core::{
    Error,
    answer::{Answer, PartAnswer},
    card::{Card, Draft, Effect, Kind, Reply},
    desk::Closed,
    endorse,
    fleet::AgentState,
    framed,
    id::PushId,
    notice::{self, Push, PushType, Recipient, View},
    receipt::{self, ClockSample, Receipt, ReceiptBatch},
    record::{Event, Seen},
    seal, session,
    trust::{DeviceKeys, Level, PublicKey, sign},
};

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn encoded(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

fn key(name: &str) -> Value {
    let secret = secret(name);
    json!({
        "private_hex": hex(&secret.to_bytes()),
        "public": encoded(&secret.public_key().to_sec1_bytes()),
    })
}

/// Compares `value` with the file, or writes the file.
fn vectors(name: &str, value: &Value) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures/vectors")
        .join(format!("{name}.json"));
    if std::env::var_os("BELL_WRITE_VECTORS").is_some_and(|value| value == "1") {
        let text = serde_json::to_string_pretty(value).unwrap();
        fs::write(&path, format!("{text}\n")).unwrap();
        return;
    }
    let written: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert!(
        &written == value,
        "{name}.json differs from what this program does now"
    );
}

/// The same change on a card, with the digest of the changed card.
fn redone(mut card: Card, change: impl FnOnce(&mut Card)) -> Card {
    change(&mut card);
    card.digest = card.compute_digest();
    card
}

/// A plan in Japanese and emoji whose body is too long for a card.
fn plan() -> Draft {
    Draft {
        kind: Kind::Plan,
        title: "計画の承認 🧪".to_owned(),
        body: "1. 試験を書く\n2. 実装する 🚀\n".repeat(30),
        parts: vec![part(vec![
            choice("c1", "この計画で進める", Effect::Allow, Level::Unlocked),
            choice("c2", "計画を続ける", Effect::Deny, Level::Locked),
            choice("c3", "今後も許可する", Effect::AllowMore, Level::Unlocked),
        ])],
        ..approval()
    }
}

/// Nothing but what a card must have.
fn bare() -> Draft {
    Draft {
        agent: String::new(),
        place: String::new(),
        kind: Kind::Text,
        title: String::new(),
        body: String::new(),
        parts: Vec::new(),
        ..approval()
    }
}

/// A file as macOS names it, with the sound marks as characters of their own,
/// and signs that only a variation selector makes emoji. Whoever normalises the
/// text, or takes the selector for a hidden character, gets another digest. It
/// also is the one card here that does not live for exactly a day.
fn as_written() -> Draft {
    Draft {
        place: "フ\u{309a}ロシ\u{3099}ェクト".to_owned(),
        body: "rm \"か\u{3099}そ\u{3099}う ⚠\u{fe0f}.txt\"".to_owned(),
        parts: vec![part(vec![
            choice("c1", "許可 ✔\u{fe0f}", Effect::Allow, Level::Unlocked),
            choice("c2", "拒否", Effect::Deny, Level::Locked),
        ])],
        expires_ms: approval().asked_ms + 90 * 60_000,
        ..approval()
    }
}

fn cards() -> [(&'static str, Card); 5] {
    [
        ("approval", approval()),
        ("two parts in Japanese", two_parts()),
        ("plan with a cut body", plan()),
        ("text question with empty fields", bare()),
        ("text that must not be normalised", as_written()),
    ]
    .map(|(name, draft)| (name, draft.finish().unwrap()))
}

#[test]
fn card() {
    let cases = cards().map(|(name, card)| {
        json!({
            "name": name,
            "card": card,
            "framed_hex": hex(&card.digest_bytes()),
            "digest": card.digest,
        })
    });
    let whole = approval().finish().unwrap();
    let mut edited = whole.clone();
    edited.body = "git push --force origin main".to_owned();
    let refused = [
        ("text changed, digest kept", edited, Error::Digest),
        (
            "other version",
            redone(whole.clone(), |card| card.v = 2),
            Error::Version,
        ),
        (
            "text shown backwards",
            redone(whole.clone(), |card| card.title.push('\u{202e}')),
            Error::Characters("title"),
        ),
        (
            "a label on two lines",
            redone(whole.clone(), |card| {
                card.parts[0].choices[0].label = "Deny\n2. Allow".to_owned();
            }),
            Error::Characters("label"),
        ),
        (
            "a lasting permission without presence",
            redone(whole, |card| {
                card.parts[0].choices[0].effect = Effect::AllowMore;
            }),
            Error::Shape("need"),
        ),
    ];
    let refused = refused.map(|(name, card, error)| {
        assert_eq!(card.check(), Err(error));
        json!({ "name": name, "card": card, "why": error.to_string() })
    });
    vectors(
        "card",
        &json!({
            "about": "framed_hex is hashed into digest. A device refuses every card under `refused`; only the first has a wrong digest.",
            "cases": cases,
            "refused": refused,
        }),
    );
}

#[test]
fn answer_envelopes() {
    let phone = Device::new("phone", true);
    let whole = approval().finish().unwrap();
    let two = two_parts().finish().unwrap();
    let own = |text: &str| PartAnswer {
        choices: Vec::new(),
        text: Some(text.to_owned()),
    };
    let mut several = answer(&phone, &two, Level::Unlocked, &[&["c1"], &["d1", "d3"]]);
    several.answers[0] = own("MySQL にして 🙏");
    several.surface = "watch_app".to_owned();
    let presence = Answer {
        surface: "app".to_owned(),
        ..answer(&phone, &whole, Level::Presence, &[&["c1"]])
    };
    let kept = as_written().finish().unwrap();
    let mut allowed = answer(&phone, &kept, Level::Unlocked, &[&["c1"]]);
    allowed.surface = "activity".to_owned();
    // Texts of a person are composed (NFC) before they are signed, so
    // decomposed ones stand only in cards.
    let sign = Answer {
        reply: Some("⚠\u{fe0f} がぞう.txt は消さないで".to_owned()),
        ..answer(&phone, &kept, Level::Unlocked, &[])
    };
    let reply = Answer {
        reply: Some("先に試験を実行して。\nそのあとで push".to_owned()),
        request: request(3),
        ..answer(&phone, &whole, Level::Unlocked, &[])
    };
    let cases = [
        (
            "deny from a locked phone",
            answer(&phone, &whole, Level::Locked, &[&["c2"]]),
        ),
        ("allow with presence", presence),
        ("allow what must not be normalised", allowed),
        ("two parts, own words and two choices", several),
        ("reply on two lines", reply),
        ("reply with a sign that a selector makes an emoji", sign),
    ];
    let first = phone.sign(cases[0].1.clone());
    let cases = cases.map(|(name, answer)| {
        let answer = phone.sign(answer);
        answer.verify(&phone.keys).unwrap();
        json!({
            "name": name,
            "framed_hex": hex(&answer.signed_bytes()),
            "answer": answer,
        })
    });
    let refused = [
        (
            "other choice",
            Answer {
                answers: vec![PartAnswer {
                    choices: vec!["c1".to_owned()],
                    text: None,
                }],
                ..first.clone()
            },
        ),
        (
            "other level, same key",
            Answer {
                level: Level::Unlocked,
                ..first.clone()
            },
        ),
        (
            "other question",
            Answer {
                question: question(2),
                ..first.clone()
            },
        ),
        (
            "other time",
            Answer {
                sent_ms: first.sent_ms + 1,
                ..first
            },
        ),
    ];
    let refused = refused.map(|(name, answer)| {
        assert_eq!(answer.verify(&phone.keys), Err(Error::Signature));
        json!({ "name": name, "answer": answer })
    });
    vectors(
        "answer",
        &json!({
            "about": "answer.signature is ECDSA P-256 with SHA-256 over framed_hex, r || s in base64url, by the key of answer.level. No signature under `refused` verifies.",
            "keys": { "everyday": key("phone everyday"), "presence": key("phone presence") },
            "cases": cases,
            "refused": refused,
        }),
    );
}

#[test]
fn seal_bytes() {
    let device = secret("seal");
    let ephemeral = secret("ephemeral");
    let nonce: [u8; 12] = std::array::from_fn(|index| index as u8);
    let mut random = [0; seal::RANDOM_LEN];
    random[..32].copy_from_slice(&ephemeral.to_bytes());
    random[32..].copy_from_slice(&nonce);
    let japanese = r#"{"body":"許可しますか？ 🔔"}"#;
    let cases = [
        ("alert", seal::ALERT, japanese),
        ("activity", seal::ACTIVITY, japanese),
        ("empty", seal::ALERT, ""),
    ]
    .map(|(name, info, plaintext)| {
        let text = plaintext.as_bytes();
        let sealed = seal::seal_with(&device.public_key(), text, info, &ephemeral, &nonce).unwrap();
        // The random bytes of a push are the one-time key and then the nonce.
        assert_eq!(
            seal::seal(&device.public_key(), text, info, &random).unwrap(),
            sealed
        );
        assert_eq!(seal::open(&device, &sealed, info).unwrap(), text);
        json!({
            "name": name,
            "info": std::str::from_utf8(info).unwrap(),
            "plaintext": plaintext,
            "sealed": encoded(&sealed),
        })
    });
    let sealed = URL_SAFE_NO_PAD
        .decode(cases[0]["sealed"].as_str().unwrap())
        .unwrap();
    let mut changed = sealed.clone();
    *changed.last_mut().unwrap() ^= 1;
    let refused = [
        ("last byte changed", seal::ALERT, changed),
        (
            "one byte short",
            seal::ALERT,
            sealed[..sealed.len() - 1].to_vec(),
        ),
        ("an alert as an activity", seal::ACTIVITY, sealed),
    ]
    .map(|(name, info, sealed)| {
        assert_eq!(seal::open(&device, &sealed, info), Err(Error::Open));
        json!({
            "name": name,
            "info": std::str::from_utf8(info).unwrap(),
            "sealed": encoded(&sealed),
        })
    });
    vectors(
        "seal",
        &json!({
            "about": "sealed = one-time public key (65) || nonce (12) || AES-256-GCM text and tag, in base64url. Nothing under `refused` opens.",
            "device": key("seal"),
            "ephemeral": key("ephemeral"),
            "nonce_hex": hex(&nonce),
            "cases": cases,
            "refused": refused,
        }),
    );
}

#[test]
fn receipt_batches() {
    let phone = Device::new("phone", true);
    let receipt = |number: u8, event, opened: bool, surface: &str| Receipt {
        push: PushId::from_bytes([number; 16]),
        question: opened.then(|| question(number)),
        event,
        at_ms: 1_798_104_297_000 + u64::from(number),
        opened,
        surface: surface.to_owned(),
    };
    let clock = ClockSample {
        sent_ms: 1_798_104_300_000,
        hub_ms: 1_798_104_298_520,
        round_trip_ms: 41,
    };
    let cases = [
        ("none", Vec::<Receipt>::new()),
        (
            "one that did not open, then two of another push",
            vec![
                receipt(1, Seen::Received, false, "phone"),
                receipt(2, Seen::Received, true, "phone"),
                receipt(2, Seen::Pressed, true, "watch"),
            ],
        ),
    ]
    .map(|(name, receipts)| {
        let body = receipt::batch(&host(), phone.id, &receipts, clock, &phone.everyday).unwrap();
        let events = ReceiptBatch::from_json(&body)
            .unwrap()
            .accept(&host(), &phone.keys)
            .unwrap();
        for event in &events {
            assert!(matches!(
                event,
                Event::Receipt {
                    offset_ms: -1_500,
                    error_ms: 21,
                    ..
                }
            ));
        }
        let raw = serde_json::to_string(&receipts).unwrap();
        let content = framed::sha256(raw.as_bytes());
        json!({
            "name": name,
            "receipts_json": raw,
            "content_hex": hex(&content),
            "framed_hex": hex(&receipt::signed_bytes(&host(), &phone.id, &content)),
            "body": String::from_utf8(body).unwrap(),
            "record": events,
        })
    });
    vectors(
        "receipt",
        &json!({
            "about": "content_hex is SHA-256 of receipts_json, which stands in body byte for byte; body.signature is over framed_hex. record is what the hub writes; offset_ms = hub_ms - (sent_ms + round_trip_ms / 2), error_ms = round_trip_ms / 2; the first half is rounded down, the second up.",
            "hub": host(),
            "device": phone.id,
            "everyday": key("phone everyday"),
            "cases": cases,
        }),
    );
}

#[test]
fn session_and_link() {
    let phone = Device::new("phone", true);
    let nonce: [u8; 32] = std::array::from_fn(|index| 255 - index as u8);
    let identity = PublicKey::from_point(&secret("satellite").public_key().to_sec1_bytes());
    let satellite = session::host_id(&identity.unwrap());
    let opened = session::session_bytes(&host(), &phone.id, &nonce);
    let linked = session::link_bytes(&host(), &satellite, &nonce);
    vectors(
        "session",
        &json!({
            "about": "host is SHA-256 of the identity's 65-byte point. Each signature is over its framed_hex.",
            "hub": host(),
            "nonce_hex": hex(&nonce),
            "session": {
                "device": phone.id,
                "everyday": key("phone everyday"),
                "framed_hex": hex(&opened),
                "signature": sign(&phone.everyday, &opened),
            },
            "link": {
                "host": satellite,
                "identity": key("satellite"),
                "framed_hex": hex(&linked),
                "signature": sign(&signing("satellite"), &linked),
            },
        }),
    );
}

/// A known phone vouches for the device with the private keys 32 x 01, 02 and 03.
#[test]
fn endorsements() {
    let point = |byte: u8| {
        let secret = SecretKey::from_slice(&[byte; 32]).unwrap();
        PublicKey::from_point(&secret.public_key().to_sec1_bytes()).unwrap()
    };
    let phone = Device::new("phone", true);
    let presence = phone.keys.presence.as_ref().unwrap();
    let device = phone.id;
    let case = |kind: &str| {
        let keys = DeviceKeys {
            everyday: point(1),
            presence: (kind != "watch").then(|| point(2)),
        };
        let signed = endorse::endorse_bytes(&host(), &device, &keys, &point(3));
        let signature = sign(&phone.presence, &signed);
        endorse::verify_endorsement(presence, &signature, &host(), &device, &keys, &point(3))
            .unwrap();
        json!({
            "kind": kind,
            "keys": keys,
            "seal": point(3),
            "framed_hex": hex(&signed),
            "sha256": hex(&framed::sha256(&signed)),
            "digits": endorse::digits(&host(), &keys, &point(3)),
            "signature": signature,
        })
    };
    let cases = [case("tablet"), case("watch")];
    // Computed by a separate program.
    let hashes = [
        "ba75ef8960eb5b05821621d709e57014f1016f0439ec3591ed167b6c2302653b",
        "22e22a3b46c944bfc9d292ef33c52490995bb317f56099ebe7688f78f1300c59",
    ];
    assert_eq!([&cases[0]["sha256"], &cases[1]["sha256"]], hashes);
    vectors(
        "endorse",
        &json!({
            "about": "The new device has the private keys 32 x 01 (everyday), 02 (presence) and 03 \
                      (seal). Each signature is over its framed_hex, with presence of a known \
                      device. digits are for a person to compare.",
            "hub": host(),
            "device": device,
            "presence": key("phone presence"),
            "cases": cases,
        }),
    );
}

fn opened(key: &SecretKey, push: &Push) -> String {
    let body: Value = serde_json::from_slice(&push.body).unwrap();
    let (place, info) = match push.push_type {
        PushType::Alert => ("/sealed", seal::ALERT),
        PushType::LiveActivity => ("/aps/content-state/sealed", seal::ACTIVITY),
    };
    let sealed = body.pointer(place).unwrap().as_str().unwrap();
    let sealed = URL_SAFE_NO_PAD.decode(sealed).unwrap();
    String::from_utf8(seal::open(key, &sealed, info).unwrap()).unwrap()
}

#[test]
fn notice_pushes() {
    let device = secret("seal");
    let public = PublicKey::from_point(&device.public_key().to_sec1_bytes()).unwrap();
    let random: [u8; seal::RANDOM_LEN] = std::array::from_fn(|index| 7 + index as u8);
    let to = Recipient {
        seal: &public,
        push: PushId::from_bytes([0xab; 16]),
        seq: 17,
        random: &random,
    };
    let two = two_parts().finish().unwrap();
    let mut large = two_parts();
    large.parts = (0..4_u8)
        .map(|number| {
            let label = "長い選択肢の説明".repeat(3);
            let choices = (0..4_u8).map(|index| {
                choice(
                    &format!("c{number}{index}"),
                    &label,
                    Effect::Pick,
                    Level::Locked,
                )
            });
            let mut asked = part(choices.collect());
            asked.header = format!("質問 {}", number + 1);
            asked.text = "とても長い質問です。".repeat(8);
            asked
        })
        .collect();
    large.body = options(&large.parts, || "選ぶとどうなるかの説明です。".to_owned());
    let large = large.finish().unwrap();
    let mut fleet = hosts(3, "pro-dev", &[AgentState::Working, AgentState::Finished]);
    fleet[2].name = "自宅".to_owned();
    fleet[2].agents[0].state = AgentState::Waiting;
    let view = View {
        card: Some(&two),
        hosts: &fleet,
        now_ms: NOW_MS,
    };
    let calm = View { card: None, ..view };
    let ended = Closed::AnsweredAtTerminal;
    let unanswerable = Draft {
        parts: vec![part(Vec::new())],
        reply: Reply::None,
        ..approval()
    };
    let unanswerable = unanswerable.finish().unwrap();
    let kept = as_written().finish().unwrap();
    let pushes = [
        ("ask with its card", notice::ask(&to, &two, 1, NOW_MS)),
        (
            "ask that only a terminal can answer",
            notice::ask(&to, &unanswerable, 1, NOW_MS),
        ),
        (
            "ask that expires after 90 minutes, with text that must not be normalised",
            notice::ask(&to, &kept, 1, NOW_MS),
        ),
        (
            "ask whose card does not fit",
            notice::ask(&to, &large, 2, NOW_MS),
        ),
        (
            "gone",
            notice::gone(&to, two.question, ended, Some(&two), 0, NOW_MS),
        ),
        (
            "gone after the card was forgotten",
            notice::gone(&to, two.question, Closed::Withdrawn, None, 3, NOW_MS),
        ),
        (
            "activity start",
            notice::activity_start(&to, &host(), &view),
        ),
        ("activity update", notice::activity_update(&to, &view, true)),
        (
            "activity update without a question",
            notice::activity_update(&to, &calm, false),
        ),
        ("activity end", notice::activity_end(&to, &calm, 0)),
    ];
    let cases = pushes.map(|(name, push)| {
        let push = push.unwrap();
        assert_eq!(
            opened(&device, &push).contains("\"brief\""),
            name.contains("fit") || name == "gone"
        );
        json!({
            "name": name,
            "push_type": push.push_type.header(),
            "priority": push.priority,
            "topic_suffix": push.topic_suffix,
            "collapse_id": push.collapse_id,
            "expiration_s": push.expiration_s,
            "plaintext": opened(&device, &push),
            "body": String::from_utf8(push.body).unwrap(),
        })
    });
    vectors(
        "notice",
        &json!({
            "about": "body is the whole payload; plaintext is what its sealed text opens to with the device's key.",
            "device": key("seal"),
            "push": to.push,
            "apns_id": to.push.uuid(),
            "random_hex": hex(&random),
            "cases": cases,
        }),
    );
}
