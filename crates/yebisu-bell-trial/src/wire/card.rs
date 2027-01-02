use serde::{Deserialize, Serialize};

use super::frame::{Frame, b64, hex, unhex};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Card {
    pub v: u32,
    pub question: String,
    pub host: String,
    pub host_name: String,
    pub agent: String,
    pub place: String,
    pub kind: String,
    pub title: String,
    pub body: String,
    pub body_cut: bool,
    pub parts: Vec<Part>,
    pub reply: String,
    pub evidence: String,
    pub asked_ms: u64,
    pub expires_ms: u64,
    pub digest: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    pub header: String,
    pub text: String,
    pub multi: bool,
    pub custom: bool,
    pub choices: Vec<Choice>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub id: String,
    pub label: String,
    pub effect: String,
    pub need: String,
}

impl Card {
    /// The digest as a device computes it from what it shows. `None` when an
    /// identifier is not well formed.
    pub fn computed_digest(&self) -> Option<[u8; 32]> {
        let mut frame = Frame::new("yebisu-bell-card-v1")
            .bytes(&unhex::<16>(&self.question)?)
            .bytes(&unhex::<32>(&self.host)?)
            .text(&self.host_name)
            .text(&self.agent)
            .text(&self.place)
            .text(&self.kind)
            .text(&self.title)
            .text(&self.body)
            .u8(u8::from(self.body_cut))
            .count(self.parts.len());
        for part in &self.parts {
            frame = frame
                .text(&part.header)
                .text(&part.text)
                .u8(u8::from(part.multi))
                .u8(u8::from(part.custom))
                .count(part.choices.len());
            for choice in &part.choices {
                frame = frame
                    .text(&choice.id)
                    .text(&choice.label)
                    .text(&choice.effect)
                    .text(&choice.need);
            }
        }
        Some(
            frame
                .text(&self.reply)
                .bytes(&unhex::<32>(&self.evidence)?)
                .u64(self.asked_ms)
                .u64(self.expires_ms)
                .sha256(),
        )
    }

    /// True when the card is the one its digest speaks of.
    pub fn is_genuine(&self) -> bool {
        self.computed_digest()
            .is_some_and(|digest| hex(&digest) == self.digest)
    }

    /// Every text a person can read on the card, for finding a marker in it.
    pub fn texts(&self) -> impl Iterator<Item = &str> {
        let parts = self.parts.iter().flat_map(|part| {
            [part.header.as_str(), part.text.as_str()]
                .into_iter()
                .chain(part.choices.iter().map(|choice| choice.label.as_str()))
        });
        [self.title.as_str(), self.body.as_str()]
            .into_iter()
            .chain(parts)
    }
}

/// Bytes of a label.
pub const LONGEST_LABEL: usize = 96;

/// The trust levels in rising order; `None` for a word that is not a level.
pub fn rank(level: &str) -> Option<u8> {
    match level {
        "locked" => Some(0),
        "unlocked" => Some(1),
        "presence" => Some(2),
        _ => None,
    }
}

/// `apns-collapse-id` of a question.
pub fn collapse_id(question: &[u8; 16]) -> String {
    let digest = Frame::new("yebisu-bell-card-v1").bytes(question).sha256();
    let mut text = b64(&digest);
    text.truncate(32);
    text
}
