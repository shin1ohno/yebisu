//! What an agent adapter hands to the origin: the question without the
//! identifiers and times that only the origin gives.

use crate::{
    Result,
    card::{Card, Draft, Kind, Part, Reply},
    framed,
    id::{EvidenceHash, HostId, QuestionId},
};

/// The longest evidence kept, in bytes; longer text is cut in the middle by the
/// adapter, which then also raises the need of every allowing choice.
pub const MAX_EVIDENCE: usize = 512 * 1024;

/// A question as an adapter understood it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub agent: String,
    pub place: String,
    pub kind: Kind,
    pub title: String,
    pub body: String,
    pub parts: Vec<Part>,
    pub reply: Reply,
    /// The complete command, diff or plan, cleaned.
    pub evidence: String,
}

/// What only the origin knows.
#[derive(Clone, Copy, Debug)]
pub struct Stamp<'a> {
    pub question: QuestionId,
    pub host: HostId,
    pub host_name: &'a str,
    pub asked_ms: u64,
    pub expires_ms: u64,
}

impl Ask {
    pub fn into_card(self, stamp: Stamp<'_>) -> Result<Card> {
        Draft {
            question: stamp.question,
            host: stamp.host,
            host_name: stamp.host_name.to_owned(),
            agent: self.agent,
            place: self.place,
            kind: self.kind,
            title: self.title,
            body: self.body,
            parts: self.parts,
            reply: self.reply,
            evidence: EvidenceHash::from_bytes(framed::sha256(self.evidence.as_bytes())),
            asked_ms: stamp.asked_ms,
            expires_ms: stamp.expires_ms,
        }
        .finish()
    }
}
