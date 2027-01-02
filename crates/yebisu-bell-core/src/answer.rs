//! The signed answer envelope, and whether it fits the card it names.

use crate::{
    Error, MAX_JSON, Result,
    card::{Card, Part},
    framed::{ANSWER, Framed},
    id::{DeviceId, Digest, HostId, QuestionId, RequestId},
    text,
    trust::{DeviceKeys, Level},
};
use serde::{Deserialize, Serialize};

pub const MAX_REPLY: usize = 2_000;
const MAX_SURFACE: usize = 16;

/// The answer to one part of a question.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartAnswer {
    #[serde(default)]
    pub choices: Vec<String>,
    #[serde(default)]
    pub text: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    pub v: u8,
    pub device: DeviceId,
    pub level: Level,
    pub question: QuestionId,
    pub host: HostId,
    pub digest: Digest,
    #[serde(default)]
    pub answers: Vec<PartAnswer>,
    #[serde(default)]
    pub reply: Option<String>,
    pub request: RequestId,
    pub sent_ms: u64,
    pub surface: String,
    #[serde(default)]
    pub signature: String,
}

/// Why a well-signed answer does not fit its question.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Misfit {
    /// The device saw something else than what is open now.
    Changed,
    /// A choice, a count or a text the card does not offer.
    NotOffered,
    /// The signature proves less than this choice needs.
    NeedsMoreTrust,
}

impl Answer {
    pub fn from_json(json: &[u8]) -> Result<Self> {
        if json.len() > MAX_JSON {
            return Err(Error::Size("answer"));
        }
        let answer: Self = serde_json::from_slice(json).map_err(|_| Error::Json)?;
        answer.check()?;
        Ok(answer)
    }

    /// Shape and limits only; says nothing about who sent it.
    pub fn check(&self) -> Result<()> {
        if self.v != 1 {
            return Err(Error::Version);
        }
        if self.answers.len() > crate::card::MAX_PARTS {
            return Err(Error::Size("answers"));
        }
        for part in &self.answers {
            if part.choices.len() > crate::card::MAX_CHOICES {
                return Err(Error::Size("choices"));
            }
            if let Some(text) = &part.text {
                written(text)?;
            }
        }
        if let Some(reply) = &self.reply {
            written(reply)?;
        }
        if self.reply.is_some() != self.answers.is_empty() {
            return Err(Error::Shape("answer"));
        }
        surface(&self.surface)
    }

    /// The bytes the device signs.
    pub fn signed_bytes(&self) -> Vec<u8> {
        let mut framed = Framed::new(ANSWER)
            .bytes(self.host.as_bytes())
            .bytes(self.device.as_bytes())
            .text(self.level.name())
            .bytes(self.question.as_bytes())
            .bytes(self.digest.as_bytes())
            .count(self.answers.len());
        for part in &self.answers {
            framed = framed.count(part.choices.len());
            for choice in &part.choices {
                framed = framed.text(choice);
            }
            framed = framed
                .flag(part.text.is_some())
                .text(part.text.as_deref().unwrap_or_default());
        }
        framed
            .flag(self.reply.is_some())
            .text(self.reply.as_deref().unwrap_or_default())
            .bytes(self.request.as_bytes())
            .u64(self.sent_ms)
            .text(&self.surface)
            .finish()
    }

    /// Whether the key for the claimed level signed exactly this answer.
    pub fn verify(&self, keys: &DeviceKeys) -> Result<()> {
        let key = keys.key(self.level).ok_or(Error::Signature)?;
        key.verify(&self.signed_bytes(), &self.signature)
    }

    /// Whether this answer fits `card`. The caller has checked the signature
    /// and that the card's question is open.
    pub fn fits(&self, card: &Card) -> std::result::Result<(), Misfit> {
        if self.question != card.question || self.host != card.host || self.digest != card.digest {
            return Err(Misfit::Changed);
        }
        if self.reply.is_some() {
            let need = card.reply.need().ok_or(Misfit::NotOffered)?;
            return self.proves(need);
        }
        if self.answers.len() != card.parts.len() || card.parts.is_empty() {
            return Err(Misfit::NotOffered);
        }
        for (answer, part) in self.answers.iter().zip(&card.parts) {
            self.fits_part(answer, part, card)?;
        }
        Ok(())
    }

    fn proves(&self, need: Level) -> std::result::Result<(), Misfit> {
        (self.level >= need)
            .then_some(())
            .ok_or(Misfit::NeedsMoreTrust)
    }

    fn fits_part(
        &self,
        answer: &PartAnswer,
        part: &Part,
        card: &Card,
    ) -> std::result::Result<(), Misfit> {
        let count = answer.choices.len() + usize::from(answer.text.is_some());
        if count == 0 || (count > 1 && !part.multi) {
            return Err(Misfit::NotOffered);
        }
        for (index, id) in answer.choices.iter().enumerate() {
            if answer.choices[..index].contains(id) {
                return Err(Misfit::NotOffered);
            }
            let choice = part
                .choices
                .iter()
                .find(|choice| &choice.id == id)
                .ok_or(Misfit::NotOffered)?;
            self.proves(choice.need)?;
        }
        if answer.text.is_some() {
            if !part.custom {
                return Err(Misfit::NotOffered);
            }
            // A person's own words can say anything, like a reply.
            self.proves(
                card.reply
                    .need()
                    .unwrap_or(Level::Unlocked)
                    .max(Level::Unlocked),
            )?;
        }
        Ok(())
    }
}

/// Where a person pressed or saw something: a short word, because it is
/// written to the record, where no text of a person or an agent may go.
pub(crate) fn surface(value: &str) -> Result<()> {
    let named = !value.is_empty()
        && value.len() <= MAX_SURFACE
        && value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte == b'_');
    named.then_some(()).ok_or(Error::Shape("surface"))
}

/// Text a person wrote: bounded, not blank, and free of anything that is not
/// plain text, so it can never carry a terminal control sequence.
fn written(value: &str) -> Result<()> {
    if value.len() > MAX_REPLY || value.trim().is_empty() {
        return Err(Error::Size("reply"));
    }
    if value
        .chars()
        .any(|character| character != '\n' && !text::is_plain(character))
    {
        return Err(Error::Characters("reply"));
    }
    Ok(())
}
