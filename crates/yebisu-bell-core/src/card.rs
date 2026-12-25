//! The card: a question as every device shows it, and the digest that an
//! answer must repeat.

use crate::{
    Error, MAX_JSON, Result,
    framed::{self, CARD, Framed},
    id::{Digest, EvidenceHash, HostId, QuestionId},
    text,
    trust::Level,
};
use serde::{Deserialize, Serialize};

pub const MAX_PARTS: usize = 4;
pub const MAX_CHOICES: usize = 8;
pub const MAX_TITLE: usize = 96;
pub const MAX_BODY: usize = 900;
pub const MAX_TEXT: usize = 360;
pub const MAX_LABEL: usize = 96;
pub const MAX_HEADER: usize = 48;
pub const MAX_NAME: usize = 64;
const MAX_CHOICE_ID: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A tool call that waits for permission.
    Approval,
    /// The agent's own question with options.
    Choice,
    /// A plan that waits for approval.
    Plan,
    /// The agent waits for free text.
    Text,
}

impl Kind {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Approval => "approval",
            Self::Choice => "choice",
            Self::Plan => "plan",
            Self::Text => "text",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    Allow,
    /// Also writes a permission that outlives this question.
    AllowMore,
    Deny,
    Pick,
}

impl Effect {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::AllowMore => "allow_more",
            Self::Deny => "deny",
            Self::Pick => "pick",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub id: String,
    pub label: String,
    pub effect: Effect,
    pub need: Level,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    pub header: String,
    pub text: String,
    /// Several choices may be picked.
    pub multi: bool,
    /// The person may answer in their own words.
    pub custom: bool,
    pub choices: Vec<Choice>,
}

/// Whether the question as a whole takes free text, and what that needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reply {
    None,
    Locked,
    Unlocked,
    Presence,
}

impl Reply {
    pub const fn need(self) -> Option<Level> {
        match self {
            Self::None => None,
            Self::Locked => Some(Level::Locked),
            Self::Unlocked => Some(Level::Unlocked),
            Self::Presence => Some(Level::Presence),
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Locked => "locked",
            Self::Unlocked => "unlocked",
            Self::Presence => "presence",
        }
    }
}

/// What the origin knows before the card is sealed by its digest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    pub question: QuestionId,
    pub host: HostId,
    pub host_name: String,
    pub agent: String,
    pub place: String,
    pub kind: Kind,
    pub title: String,
    pub body: String,
    pub parts: Vec<Part>,
    pub reply: Reply,
    pub evidence: EvidenceHash,
    pub asked_ms: u64,
    pub expires_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Card {
    pub v: u8,
    pub question: QuestionId,
    pub host: HostId,
    pub host_name: String,
    pub agent: String,
    pub place: String,
    pub kind: Kind,
    pub title: String,
    pub body: String,
    pub body_cut: bool,
    pub parts: Vec<Part>,
    pub reply: Reply,
    pub evidence: EvidenceHash,
    pub asked_ms: u64,
    pub expires_ms: u64,
    pub digest: Digest,
}

impl Draft {
    /// Cleans and cuts every text, checks the shape and fixes the digest.
    ///
    /// A choice that would allow something whose text was cut, or whose end can
    /// be out of sight, needs presence: only the app, which loads the complete
    /// evidence, may then allow it. The title counts, because it names the tool
    /// that would run. A plan is excepted: approving it runs nothing, because
    /// every later call still asks.
    pub fn finish(self) -> Result<Card> {
        let (body, body_cut) = text::cut(&text::clean(&self.body), MAX_BODY);
        let line = |value: &str, limit| text::cut(&text::clean_line(value), limit);
        let (title, title_cut) = line(&self.title, MAX_TITLE);
        let mut parts = self.parts;
        let mut unseen = body_cut || title_cut || text::hides_its_end(&body);
        for part in &mut parts {
            let (header, cut) = line(&part.header, MAX_HEADER);
            part.header = header;
            unseen |= cut;
            let (shown, cut) = text::cut(&text::clean(&part.text), MAX_TEXT);
            unseen |= cut || text::hides_its_end(&shown);
            part.text = shown;
            for choice in &mut part.choices {
                let (label, cut) = line(&choice.label, MAX_LABEL);
                choice.label = label;
                unseen |= cut;
            }
        }
        if unseen && self.kind != Kind::Plan {
            for choice in parts.iter_mut().flat_map(|part| &mut part.choices) {
                if matches!(choice.effect, Effect::Allow) {
                    choice.need = Level::Presence;
                }
            }
        }
        for choice in parts.iter_mut().flat_map(|part| &mut part.choices) {
            if matches!(choice.effect, Effect::AllowMore) {
                choice.need = Level::Presence;
            }
        }
        let mut card = Card {
            v: 1,
            question: self.question,
            host: self.host,
            host_name: line(&self.host_name, MAX_NAME).0,
            agent: line(&self.agent, MAX_NAME).0,
            place: line(&self.place, MAX_NAME).0,
            kind: self.kind,
            title,
            body,
            body_cut,
            parts,
            reply: self.reply,
            evidence: self.evidence,
            asked_ms: self.asked_ms,
            expires_ms: self.expires_ms,
            digest: Digest::from_bytes([0; 32]),
        };
        card.digest = card.compute_digest();
        card.check()?;
        Ok(card)
    }
}

impl Card {
    /// The digest over everything a person sees or presses.
    pub fn compute_digest(&self) -> Digest {
        Digest::from_bytes(framed::sha256(&self.digest_bytes()))
    }

    /// The bytes that [`Self::compute_digest`] hashes.
    pub fn digest_bytes(&self) -> Vec<u8> {
        let mut framed = Framed::new(CARD)
            .bytes(self.question.as_bytes())
            .bytes(self.host.as_bytes())
            .text(&self.host_name)
            .text(&self.agent)
            .text(&self.place)
            .text(self.kind.name())
            .text(&self.title)
            .text(&self.body)
            .flag(self.body_cut)
            .count(self.parts.len());
        for part in &self.parts {
            framed = framed
                .text(&part.header)
                .text(&part.text)
                .flag(part.multi)
                .flag(part.custom)
                .count(part.choices.len());
            for choice in &part.choices {
                framed = framed
                    .text(&choice.id)
                    .text(&choice.label)
                    .text(choice.effect.name())
                    .text(choice.need.name());
            }
        }
        framed
            .text(self.reply.name())
            .bytes(self.evidence.as_bytes())
            .u64(self.asked_ms)
            .u64(self.expires_ms)
            .finish()
    }

    /// Whether a device has any way to answer. If not, only the terminal does.
    pub fn takes_answers(&self) -> bool {
        let offers = |part: &Part| part.custom || !part.choices.is_empty();
        self.reply != Reply::None || self.parts.iter().any(offers)
    }

    /// Refuses a card that breaks the contract, whoever made it.
    pub fn check(&self) -> Result<()> {
        if self.v != 1 {
            return Err(Error::Version);
        }
        let lines = [
            ("host_name", &self.host_name, MAX_NAME),
            ("agent", &self.agent, MAX_NAME),
            ("place", &self.place, MAX_NAME),
            ("title", &self.title, MAX_TITLE),
        ];
        for (name, value, limit) in lines {
            shown_line(name, value, limit)?;
        }
        shown("body", &self.body, MAX_BODY)?;
        if self.parts.len() > MAX_PARTS {
            return Err(Error::Size("parts"));
        }
        let one_part = matches!(self.kind, Kind::Approval | Kind::Plan);
        if one_part && self.parts.len() != 1 {
            return Err(Error::Shape("parts"));
        }
        let cut_call = self.body_cut && self.kind != Kind::Plan;
        let mut seen: Vec<&str> = Vec::new();
        for part in &self.parts {
            shown_line("header", &part.header, MAX_HEADER)?;
            shown("text", &part.text, MAX_TEXT)?;
            if part.choices.len() > MAX_CHOICES {
                return Err(Error::Size("choices"));
            }
            for choice in &part.choices {
                shown_line("label", &choice.label, MAX_LABEL)?;
                let presence = matches!(choice.effect, Effect::AllowMore)
                    || (cut_call && matches!(choice.effect, Effect::Allow));
                if presence && choice.need != Level::Presence {
                    return Err(Error::Shape("need"));
                }
                let id = choice.id.as_str();
                let plain = !id.is_empty()
                    && id.len() <= MAX_CHOICE_ID
                    && id.bytes().all(|byte| byte.is_ascii_alphanumeric());
                if !plain || seen.contains(&id) || choice.label.is_empty() {
                    return Err(Error::Shape("choice"));
                }
                seen.push(id);
            }
        }
        if self.expires_ms <= self.asked_ms {
            return Err(Error::Shape("expiry"));
        }
        if self.digest != self.compute_digest() {
            return Err(Error::Digest);
        }
        Ok(())
    }

    pub fn from_json(json: &[u8]) -> Result<Self> {
        if json.len() > MAX_JSON {
            return Err(Error::Size("card"));
        }
        let card: Self = serde_json::from_slice(json).map_err(|_| Error::Json)?;
        card.check()?;
        Ok(card)
    }
}

/// Like [`shown`], on one line. Devices list labels by number, so a line feed
/// in one could draw a choice that does not exist.
fn shown_line(name: &'static str, value: &str, limit: usize) -> Result<()> {
    shown(name, value, limit)?;
    (!value.contains('\n'))
        .then_some(())
        .ok_or(Error::Characters(name))
}

pub(crate) fn shown(name: &'static str, value: &str, limit: usize) -> Result<()> {
    if value.len() > limit {
        return Err(Error::Size(name));
    }
    if value
        .chars()
        .any(|character| character != '\n' && !text::is_plain(character))
    {
        return Err(Error::Characters(name));
    }
    Ok(())
}
