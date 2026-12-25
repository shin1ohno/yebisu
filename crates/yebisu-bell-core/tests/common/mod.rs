//! A device in a few lines: makes the card, signs an answer and lets the real
//! desk decide it, so the adapters are tested against what devices can send.
#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

use p256::ecdsa::SigningKey;
use yebisu_bell_core::{
    answer::{Answer, PartAnswer},
    ask::{Ask, Stamp},
    card::{Card, Effect},
    desk::{Commit, Decision, Desk, Outcome},
    id::{DeviceId, HostId, QuestionId, RequestId},
    text,
    trust::{DeviceKeys, Level, PublicKey, sign},
};

pub fn fixture(name: &str) -> Vec<u8> {
    let path = format!("{}/fixtures/{name}.json", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(path).unwrap()
}

/// The card of `ask`. Also checks that nothing deceptive can be shown.
pub fn card(ask: &Ask) -> Card {
    assert!(ask.evidence.len() <= yebisu_bell_core::ask::MAX_EVIDENCE);
    let card = ask
        .clone()
        .into_card(Stamp {
            question: QuestionId::from_bytes([1; 16]),
            host: HostId::from_bytes([2; 32]),
            host_name: "pro-dev",
            asked_ms: 1_000,
            expires_ms: 2_000,
        })
        .unwrap();
    let mut shown = vec![
        &ask.evidence,
        &card.title,
        &card.body,
        &card.place,
        &card.agent,
    ];
    for part in &card.parts {
        shown.extend([&part.header, &part.text]);
        shown.extend(part.choices.iter().map(|choice| &choice.label));
    }
    for value in shown {
        assert!(
            value
                .chars()
                .all(|character| character == '\n' || text::is_plain(character))
        );
    }
    assert!((1..=4).contains(&card.parts.len()));
    card
}

pub fn pick(choices: &[&str]) -> PartAnswer {
    PartAnswer {
        choices: choices.iter().map(|id| (*id).to_owned()).collect(),
        text: None,
    }
}

pub fn say(words: &str) -> PartAnswer {
    PartAnswer {
        choices: Vec::new(),
        text: Some(words.to_owned()),
    }
}

pub fn decide(
    card: &Card,
    level: Level,
    answers: Vec<PartAnswer>,
    reply: Option<&str>,
) -> Result<Commit, Outcome> {
    let everyday = SigningKey::from_slice(&[3; 32]).unwrap();
    let presence = SigningKey::from_slice(&[4; 32]).unwrap();
    let public = |key: &SigningKey| {
        PublicKey::from_point(key.verifying_key().to_sec1_point(false).as_bytes()).unwrap()
    };
    let keys = DeviceKeys {
        everyday: public(&everyday),
        presence: Some(public(&presence)),
    };
    let mut answer = Answer {
        v: 1,
        device: DeviceId::from_bytes([5; 16]),
        level,
        question: card.question,
        host: card.host,
        digest: card.digest,
        answers,
        reply: reply.map(str::to_owned),
        request: RequestId::from_bytes([6; 16]),
        sent_ms: 1_500,
        surface: "app".to_owned(),
        signature: String::new(),
    };
    let key = if level == Level::Presence {
        &presence
    } else {
        &everyday
    };
    answer.signature = sign(key, &answer.signed_bytes());
    let mut desk = Desk::new();
    desk.open(card.clone(), 100).unwrap();
    match desk.decide(&answer, Some(&keys), 1) {
        Decision::Commit(commit) => Ok(commit),
        Decision::Final(outcome) => Err(outcome),
        Decision::InProgress => unreachable!(),
    }
}

/// The choice with this effect, and what it needs.
pub fn choice(card: &Card, effect: Effect) -> Option<(String, Level)> {
    card.parts
        .iter()
        .flat_map(|part| &part.choices)
        .find(|choice| choice.effect == effect)
        .map(|choice| (choice.id.clone(), choice.need))
}

/// Strings meant to break a screen, a parser or a size limit.
pub fn hostile_texts() -> Vec<String> {
    vec![
        String::new(),
        " \n\t ".to_owned(),
        "\0\u{1b}[2J\u{7}\u{8}\r\nrm\r".to_owned(),
        "\u{202e}gnp.exe\u{2066}\u{200b}\u{feff}\u{ad}\u{e0041}".to_owned(),
        "許可\u{200b}".to_owned(),
        "あ".repeat(9_000),
        "x".repeat(9_000),
        "\u{202e}".repeat(9_000),
        "\n".repeat(9_000),
        "\"\\\u{1f375}".repeat(3_000),
        "$(".repeat(5_000),
    ]
}
