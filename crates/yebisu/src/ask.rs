//! The answer deck's questions (docs/answer-deck.md): what the helper on a
//! host publishes as versioned herdr-core documents, and the one path by
//! which an answer goes back.
//!
//! - `text`, `digest`, `parse`, `model`: a document, which is untrusted,
//!   becomes a typed card or is refused.
//! - `segments`, `flags`, `rows`: how the card shows its evidence.
//! - `ledger`: one answer from the press to the agent's own record. It is
//!   the only thing that lets an answer be written, and lets it once.
//! - `book`: what one host's worker last read, and the ledger, for the UI.
//! - `worker`: the thread that reads and writes for one connection.
//! - `notice`: terminals that wait without a card.
//! - `deck`: which card is on the screen and what a press on it means.
//! - `journal`: the record on the device, without question text.
// keep-sorted start
pub(crate) mod book;
pub(crate) mod deck;
pub(crate) mod digest;
pub(crate) mod flags;
pub(crate) mod journal;
pub(crate) mod ledger;
pub(crate) mod model;
pub(crate) mod notice;
pub(crate) mod parse;
pub(crate) mod rows;
pub(crate) mod segments;
#[cfg(test)]
pub(crate) mod test_support;
#[cfg(test)]
pub(crate) mod test_table;
pub(crate) mod text;
pub(crate) mod worker;
// keep-sorted end

const PREFIX: &str = "yebisu-ask-";
/// Slots 00 to 63.
pub(crate) const SLOTS: u8 = 64;

/// 128 random bits in hexadecimal: an answer's own mark.
pub(crate) fn random_id() -> std::io::Result<String> {
    let mut bytes = [0; 16];
    std::io::Read::read_exact(&mut std::fs::File::open("/dev/urandom")?, &mut bytes)?;
    Ok(format!("{:032x}", u128::from_be_bytes(bytes)))
}

/// The device's clock, for times that are shown or recorded.
pub(crate) fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |time| {
            u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
        })
}

/// A slot's document name.
pub(crate) fn slot_name(slot: u8) -> String {
    format!("{PREFIX}{slot:02}")
}

/// The name of a slot's recommendation.
pub(crate) fn recommendation_name(slot: u8) -> String {
    format!("{PREFIX}{slot:02}-r")
}

/// What a document name means to the deck. Slots are read before what was
/// prepared for them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Name {
    Slot(u8),
    Recommendation(u8),
}

impl Name {
    pub(crate) fn document(self) -> String {
        match self {
            Self::Slot(slot) => slot_name(slot),
            Self::Recommendation(slot) => recommendation_name(slot),
        }
    }
}

pub(crate) fn parse_name(name: &str) -> Option<Name> {
    let rest = name.strip_prefix(PREFIX)?;
    let (number, recommendation) = match rest.strip_suffix("-r") {
        Some(number) => (number, true),
        None => (rest, false),
    };
    let slot = slot_number(number)?;
    Some(if recommendation {
        Name::Recommendation(slot)
    } else {
        Name::Slot(slot)
    })
}

/// Two digits, 00 to 63.
pub(crate) fn slot_number(text: &str) -> Option<u8> {
    let digits = text.len() == 2 && text.bytes().all(|byte| byte.is_ascii_digit());
    text.parse().ok().filter(|slot| digits && *slot < SLOTS)
}

#[cfg(test)]
#[path = "ask/names_tests.rs"]
mod names_tests;
