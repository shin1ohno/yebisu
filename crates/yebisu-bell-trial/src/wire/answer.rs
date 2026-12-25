use serde::{Deserialize, Serialize};

use super::frame::{Frame, hex, sha256, unhex};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    pub v: u32,
    pub device: String,
    pub level: String,
    pub question: String,
    pub host: String,
    pub digest: String,
    pub answers: Vec<PartAnswer>,
    pub reply: Option<String>,
    pub request: String,
    pub sent_ms: u64,
    pub surface: String,
    pub signature: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartAnswer {
    pub choices: Vec<String>,
    pub text: Option<String>,
}

impl Answer {
    /// The bytes under the signature. `None` when an identifier is not well
    /// formed; such an envelope cannot be signed and must be `malformed`.
    pub fn signed_bytes(&self) -> Option<Vec<u8>> {
        let mut frame = Frame::new("yebisu-bell-answer-v1")
            .bytes(&unhex::<32>(&self.host)?)
            .bytes(&unhex::<16>(&self.device)?)
            .text(&self.level)
            .bytes(&unhex::<16>(&self.question)?)
            .bytes(&unhex::<32>(&self.digest)?)
            .count(self.answers.len());
        for answer in &self.answers {
            frame = frame.count(answer.choices.len());
            for choice in &answer.choices {
                frame = frame.text(choice);
            }
            frame = optional(frame, answer.text.as_deref());
        }
        Some(
            optional(frame, self.reply.as_deref())
                .bytes(&unhex::<16>(&self.request)?)
                .u64(self.sent_ms)
                .text(&self.surface)
                .done(),
        )
    }
}

impl Answer {
    /// The record's `content`: it names the press without telling it.
    pub fn content(&self) -> Option<String> {
        self.signed_bytes().map(|bytes| hex(&sha256(&bytes)))
    }
}

/// `u8(has text), text`: an absent text is an empty field after a zero.
fn optional(frame: Frame, text: Option<&str>) -> Frame {
    frame
        .u8(u8::from(text.is_some()))
        .text(text.unwrap_or_default())
}

/// The contract shows `null` and words; anything else is kept as its JSON text
/// and then fails the comparison instead of the parsing.
fn any_text<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Option<String>, D::Error> {
    Ok(match serde_json::Value::deserialize(from)? {
        serde_json::Value::Null => None,
        serde_json::Value::String(text) => Some(text),
        other => Some(other.to_string()),
    })
}

/// What the origin says about an answer. The words are kept as text so that an
/// unknown one is reported instead of failing to parse.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Verdict {
    pub result: String,
    #[serde(default, deserialize_with = "any_text")]
    pub detail: Option<String>,
    #[serde(default)]
    pub question: Option<String>,
    #[serde(default)]
    pub request: Option<String>,
}
