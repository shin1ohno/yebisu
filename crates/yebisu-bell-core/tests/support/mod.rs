//! What the tests share: a small random generator with fixed seeds, fixed
//! keys, and made-up cards. Nothing here is secret or taken from real use.
#![allow(dead_code)]

pub mod push;

use p256::{SecretKey, ecdsa::SigningKey};
use yebisu_bell_core::{
    answer::{Answer, PartAnswer},
    card::{Card, Choice, Draft, Effect, Kind, Part, Reply},
    framed,
    id::{DeviceId, EvidenceHash, HostId, QuestionId, RequestId},
    trust::{self, DeviceKeys, Level, PublicKey},
};

/// SplitMix64: short, and the same on every machine.
#[derive(Clone, Debug)]
pub struct Random(u64);

impl Random {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^ (mixed >> 31)
    }

    /// Evenly from `0..end`; the tiny bias does not matter here.
    pub fn below(&mut self, end: usize) -> usize {
        (self.next() % end.max(1) as u64) as usize
    }

    pub fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }

    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }

    pub fn bytes<const N: usize>(&mut self) -> [u8; N] {
        let mut out = [0; N];
        for byte in &mut out {
            *byte = self.next().to_be_bytes()[0];
        }
        out
    }

    /// At most `bytes` bytes, and as many as whole characters of `script` allow.
    pub fn text(&mut self, script: Script, bytes: usize) -> String {
        let mut out = String::new();
        loop {
            let character = *self.pick(script.characters());
            if out.len() + character.len_utf8() > bytes {
                return out;
            }
            out.push(character);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Script {
    Ascii,
    Japanese,
    Emoji,
    /// Every character but the letters takes two bytes in JSON.
    Code,
    /// Every character takes two bytes in JSON.
    Quotes,
}

impl Script {
    pub const ALL: [Self; 5] = [
        Self::Ascii,
        Self::Japanese,
        Self::Emoji,
        Self::Code,
        Self::Quotes,
    ];

    fn characters(self) -> &'static [char] {
        match self {
            Self::Ascii => &[
                'a', 'g', 'i', 't', 'p', 'u', 's', 'h', '-', '/', '.', '0', '7',
            ],
            Self::Japanese => &['許', '可', 'し', 'ま', 'す', 'か', 'ェ', '。', '実', '行'],
            Self::Emoji => &['🔔', '🍣', '🧪', '🚀', '𠮷'],
            Self::Code => &[
                'a', 'x', 'i', '"', '\\', 'n', '(', ')', '\n', '🚀', 'e', '=',
            ],
            Self::Quotes => &['"', '\\'],
        }
    }
}

/// A private key that is the same in every run.
pub fn secret(name: &str) -> SecretKey {
    SecretKey::from_slice(&framed::sha256(name.as_bytes())).unwrap()
}

pub fn signing(name: &str) -> SigningKey {
    SigningKey::from(secret(name))
}

pub fn public(name: &str) -> PublicKey {
    PublicKey::from_point(&secret(name).public_key().to_sec1_bytes()).unwrap()
}

/// One device with its private keys.
#[derive(Clone)]
pub struct Device {
    pub id: DeviceId,
    pub everyday: SigningKey,
    pub presence: SigningKey,
    pub keys: DeviceKeys,
}

impl Device {
    pub fn new(name: &str, has_presence: bool) -> Self {
        let id = framed::sha256(format!("{name} id").as_bytes());
        let presence = format!("{name} presence");
        let everyday = format!("{name} everyday");
        Self {
            id: DeviceId::from_bytes(id[..16].try_into().unwrap()),
            everyday: signing(&everyday),
            presence: signing(&presence),
            keys: DeviceKeys {
                everyday: public(&everyday),
                presence: has_presence.then(|| public(&presence)),
            },
        }
    }

    /// Signs with the key that belongs to the answer's level.
    pub fn sign(&self, mut answer: Answer) -> Answer {
        let key = match answer.level {
            Level::Presence => &self.presence,
            Level::Locked | Level::Unlocked => &self.everyday,
        };
        answer.signature = trust::sign(key, &answer.signed_bytes());
        answer
    }
}

pub fn host() -> HostId {
    HostId::from_bytes(framed::sha256(b"host"))
}

pub fn question(number: u8) -> QuestionId {
    QuestionId::from_bytes([number; 16])
}

pub fn request(number: u8) -> RequestId {
    RequestId::from_bytes([number; 16])
}

pub fn choice(id: &str, label: &str, effect: Effect, need: Level) -> Choice {
    Choice {
        id: id.to_owned(),
        label: label.to_owned(),
        effect,
        need,
    }
}

pub fn part(choices: Vec<Choice>) -> Part {
    Part {
        header: String::new(),
        text: "Allow this command?".to_owned(),
        multi: false,
        custom: false,
        choices,
    }
}

/// `c1` allows, `c2` denies.
pub fn approval() -> Draft {
    Draft {
        question: question(1),
        host: host(),
        host_name: "pro-dev".to_owned(),
        agent: "claude".to_owned(),
        place: "yebisu".to_owned(),
        kind: Kind::Approval,
        title: "Bash".to_owned(),
        body: "git push origin main".to_owned(),
        parts: vec![part(vec![
            choice("c1", "Allow once", Effect::Allow, Level::Unlocked),
            choice("c2", "Deny", Effect::Deny, Level::Locked),
        ])],
        reply: Reply::Unlocked,
        evidence: EvidenceHash::from_bytes(framed::sha256(b"git push origin main")),
        asked_ms: 1_798_104_297_000,
        expires_ms: 1_798_190_697_000,
    }
}

/// Two parts: `c1`, `c2` single choice with own words; `d1`, `d2`, `d3` several.
pub fn two_parts() -> Draft {
    let pick = |id: &str, label: &str| choice(id, label, Effect::Pick, Level::Locked);
    let mut first = part(vec![pick("c1", "PostgreSQL"), pick("c2", "SQLite")]);
    first.custom = true;
    first.header = "保存先".to_owned();
    first.text = "どのデータベースを使いますか？".to_owned();
    let mut second = part(vec![
        pick("d1", "単体"),
        pick("d2", "結合"),
        pick("d3", "E2E"),
    ]);
    second.multi = true;
    second.header = "試験".to_owned();
    second.text = "どの試験を書きますか？".to_owned();
    Draft {
        kind: Kind::Choice,
        title: "質問".to_owned(),
        body: String::new(),
        parts: vec![first, second],
        ..approval()
    }
}

/// An unsigned answer to `card` at `level`.
pub fn answer(device: &Device, card: &Card, level: Level, picks: &[&[&str]]) -> Answer {
    Answer {
        v: 1,
        device: device.id,
        level,
        question: card.question,
        host: card.host,
        digest: card.digest,
        answers: picks
            .iter()
            .map(|choices| PartAnswer {
                choices: choices.iter().map(|id| (*id).to_owned()).collect(),
                text: None,
            })
            .collect(),
        reply: None,
        request: request(1),
        sent_ms: 1_798_104_301_000,
        surface: "notice".to_owned(),
        signature: String::new(),
    }
}
