//! The texts inside the seal, as a device reads them.

use crate::{
    Error, Result,
    card::{self, Card, MAX_BODY, MAX_NAME, MAX_TITLE},
    desk::Closed,
    fleet::{Counts, Host},
    id::{PushId, QuestionId},
    text,
};
use serde::{Deserialize, Serialize};

/// Hosts one Live Activity lists.
pub const MAX_HOST_ROWS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertType {
    /// An agent asks.
    Ask,
    /// The question ended; its notice is to be replaced.
    Gone,
}

/// The sealed part of an alert.
///
/// `ask` has either the card or a brief. `gone` never has a card, so that no
/// device can offer an answer to what has ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Alert {
    pub v: u8,
    pub push: PushId,
    pub seq: u64,
    #[serde(rename = "type")]
    pub kind: AlertType,
    pub card: Option<Card>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brief: Option<Brief>,
    pub question: QuestionId,
    /// Why the question ended.
    pub result: Option<Closed>,
    /// Questions that wait now.
    pub open: u32,
    pub now_ms: u64,
}

impl Alert {
    pub fn from_json(json: &[u8]) -> Result<Self> {
        let alert: Self = serde_json::from_slice(json).map_err(|_| Error::Json)?;
        alert.check()?;
        Ok(alert)
    }

    pub fn check(&self) -> Result<()> {
        if self.v != 1 {
            return Err(Error::Version);
        }
        let shape = match self.kind {
            AlertType::Ask => self.card.is_some() != self.brief.is_some() && self.result.is_none(),
            AlertType::Gone => self.card.is_none() && self.result.is_some(),
        };
        if !shape {
            return Err(Error::Shape("alert"));
        }
        if let Some(card) = &self.card {
            card.check()?;
            if card.question != self.question {
                return Err(Error::Shape("alert"));
            }
        }
        self.brief.as_ref().map_or(Ok(()), Brief::check)
    }
}

/// What a card asks, without anything to press and without a digest, so that it
/// cannot be answered. The device loads the card to answer it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Brief {
    pub title: String,
    /// What is asked, then the start of the card's body; ends in `…` when more
    /// follows.
    pub body: String,
    pub host_name: String,
    pub agent: String,
    pub place: String,
}

impl Brief {
    /// Everything of `card` that a brief may quote, in the order in which a
    /// phone shows a whole card. The questions come first: the body of a
    /// `choice` only lists the options, and a long command would push the
    /// warning in its question out of the brief.
    pub(super) fn words(card: &Card) -> String {
        let named = card.parts.len() > 1;
        let mut texts: Vec<String> = Vec::new();
        for part in &card.parts {
            texts.push(if named && !part.header.is_empty() {
                format!("【{}】{}", part.header, part.text)
            } else {
                part.text.clone()
            });
        }
        texts.push(card.body.clone());
        texts.retain(|text| !text.is_empty());
        text::start(&texts.join("\n"), MAX_BODY)
    }

    pub(super) fn of(card: &Card, words: &str, limit: usize) -> Self {
        Self {
            title: card.title.clone(),
            body: text::start(words, limit),
            host_name: card.host_name.clone(),
            agent: card.agent.clone(),
            place: card.place.clone(),
        }
    }

    fn check(&self) -> Result<()> {
        card::shown("title", &self.title, MAX_TITLE)?;
        card::shown("body", &self.body, MAX_BODY)?;
        card::shown("host_name", &self.host_name, MAX_NAME)?;
        card::shown("agent", &self.agent, MAX_NAME)?;
        card::shown("place", &self.place, MAX_NAME)
    }
}

/// One host in a Live Activity.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostRow {
    pub name: String,
    pub waiting: u32,
    pub working: u32,
    pub finished: u32,
    pub reachable: bool,
}

impl HostRow {
    fn of(host: &Host) -> Self {
        let counts = Counts::of(&host.agents);
        Self {
            // A host names itself, so its name is as untrusted as an agent's text.
            name: text::cut(&text::clean_line(&host.name), MAX_NAME).0,
            waiting: counts.waiting,
            working: counts.working,
            finished: counts.finished,
            reachable: host.reachable,
        }
    }

    /// The hosts to list: those with a waiting agent first, else in the given order.
    pub(super) fn all(hosts: &[Host]) -> Vec<Self> {
        let mut rows: Vec<Self> = hosts.iter().map(Self::of).collect();
        rows.sort_by_key(|row| row.waiting == 0);
        rows.truncate(MAX_HOST_ROWS);
        rows
    }
}

/// The sealed part of a Live Activity's state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Activity {
    pub v: u8,
    pub card: Option<Card>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brief: Option<Brief>,
    pub hosts: Vec<HostRow>,
    /// Hosts there was no room for.
    #[serde(default, skip_serializing_if = "none")]
    pub more_hosts: u32,
    pub now_ms: u64,
}

impl Activity {
    pub fn from_json(json: &[u8]) -> Result<Self> {
        let activity: Self = serde_json::from_slice(json).map_err(|_| Error::Json)?;
        activity.check()?;
        Ok(activity)
    }

    pub fn check(&self) -> Result<()> {
        if self.v != 1 {
            return Err(Error::Version);
        }
        if self.card.is_some() && self.brief.is_some() {
            return Err(Error::Shape("activity"));
        }
        if self.hosts.len() > MAX_HOST_ROWS {
            return Err(Error::Size("hosts"));
        }
        for host in &self.hosts {
            card::shown("host_name", &host.name, MAX_NAME)?;
        }
        if let Some(card) = &self.card {
            card.check()?;
        }
        self.brief.as_ref().map_or(Ok(()), Brief::check)
    }
}

fn none(count: &u32) -> bool {
    *count == 0
}
