//! Turns a person's press into a signed envelope, honest or not.

use crate::device::Device;
use crate::schedule::{Alter, Kind, Level, Nowhere, Pick, Press, Signer};
use crate::text::{one_line, shows};
use crate::wire::answer::{Answer, PartAnswer};
use crate::wire::card::{Card, Choice, LONGEST_LABEL, rank};
use crate::wire::frame::{b64, hex};
use crate::wire::keys::{Key, random};
use crate::{Error, Result};

/// What a tampered press takes from other places.
#[derive(Default)]
pub struct Borrowed {
    pub digest: Option<String>,
    pub request: Option<String>,
    /// For [`Alter::Question`] and [`Alter::Device`].
    pub question: Option<String>,
    pub device: Option<String>,
}

/// The parts of the envelope that say what the person chose.
pub fn choose(card: &Card, pick: &Pick) -> Result<(Vec<PartAnswer>, Option<String>)> {
    let one = |choices: Vec<String>| PartAnswer {
        choices,
        text: None,
    };
    let effect = |wanted: &str| -> Result<(Vec<PartAnswer>, Option<String>)> {
        let id = card
            .parts
            .iter()
            .flat_map(|part| &part.choices)
            .find(|choice| choice.effect == wanted)
            .map(|choice| choice.id.clone())
            .ok_or(Error::Shape("a card with the choice the person wants"))?;
        Ok((vec![one(vec![id])], None))
    };
    match pick {
        Pick::Allow => effect("allow"),
        Pick::Deny => effect("deny"),
        Pick::AllowMore => effect("allow_more"),
        Pick::Options(labels) => {
            let mut answers = Vec::new();
            for (part, labels) in card.parts.iter().zip(labels) {
                let ids: Option<Vec<String>> = labels
                    .iter()
                    .map(|label| {
                        // A label may be cleaned and cut on the card.
                        let label = one_line(label);
                        let is_it = |c: &&Choice| c.label == label;
                        let is_cut = |c: &&Choice| shows(&c.label, &label, LONGEST_LABEL);
                        let mut choices = part.choices.iter();
                        let choice = choices
                            .clone()
                            .find(is_it)
                            .or_else(|| choices.find(is_cut))?;
                        Some(choice.id.clone())
                    })
                    .collect();
                answers.push(one(
                    ids.ok_or(Error::Shape("a card with the agent's options"))?
                ));
            }
            Ok((answers, None))
        }
        Pick::Words(words) => Ok((
            words
                .iter()
                .map(|text| PartAnswer {
                    choices: Vec::new(),
                    text: Some(text.clone()),
                })
                .collect(),
            None,
        )),
        Pick::Reply(text) => Ok((Vec::new(), Some(text.clone()))),
        Pick::Invented => Ok((vec![one(vec!["c99".to_owned()]); card.parts.len()], None)),
        Pick::Two => {
            let two = card.parts.iter().map(|part| {
                one(part
                    .choices
                    .iter()
                    .take(2)
                    .map(|choice| choice.id.clone())
                    .collect())
            });
            Ok((two.collect(), None))
        }
        Pick::Nothing => Ok((vec![one(Vec::new()); card.parts.len()], None)),
    }
}

/// The least level that this answer needs, as an honest app claims it. A watch
/// cannot prove more than `unlocked`, and is then told so by the origin.
fn needed(device: &Device, card: &Card, answers: &[PartAnswer], reply: bool) -> Level {
    let mut need = if reply || answers.iter().any(|part| part.text.is_some()) {
        rank(&card.reply).unwrap_or_default().max(1)
    } else {
        0
    };
    let choices = card.parts.iter().flat_map(|part| &part.choices);
    for choice in choices {
        if answers.iter().any(|part| part.choices.contains(&choice.id)) {
            need = need.max(rank(&choice.need).unwrap_or_default());
        }
    }
    match need {
        0 => Level::Locked,
        2 if device.plan.kind.has_presence() => Level::Presence,
        _ => Level::Unlocked,
    }
}

/// The envelope before it is signed.
pub fn compose(device: &Device, card: &Card, pick: &Pick, level: Level) -> Result<Answer> {
    let (answers, reply) = choose(card, pick)?;
    let level = match level {
        Level::Needed => needed(device, card, &answers, reply.is_some()),
        level => level,
    };
    let surface = match (device.plan.kind, level) {
        (Kind::Watch, _) => "watch_app",
        (_, Level::Presence) => "app",
        _ => "notice",
    };
    Ok(Answer {
        v: 1,
        device: hex(&device.id()),
        level: level.word().to_owned(),
        question: card.question.clone(),
        host: card.host.clone(),
        digest: card.digest.clone(),
        answers,
        reply,
        request: hex(&random::<16>()?),
        sent_ms: device.now_ms(),
        surface: surface.to_owned(),
        signature: String::new(),
    })
}

pub fn sign(answer: &mut Answer, key: &Key, mirrored: bool) -> Result<()> {
    let bytes = answer
        .signed_bytes()
        .ok_or(Error::Crypto("an identifier is not well formed"))?;
    let signature = if mirrored {
        key.sign_mirrored(&bytes)?
    } else {
        key.sign(&bytes)
    };
    answer.signature = b64(&signature);
    Ok(())
}

fn presence_key(device: &Device) -> Result<Key> {
    device
        .presence
        .clone()
        .ok_or(Error::Crypto("this device has no presence key"))
}

pub fn envelope(device: &Device, card: &Card, plan: &Press, borrowed: Borrowed) -> Result<Answer> {
    let mut answer = compose(device, card, &plan.pick, plan.level)?;
    if let Some(digest) = borrowed.digest {
        answer.digest = digest;
    }
    if let Some(request) = borrowed.request {
        answer.request = request;
    }
    match plan.signed_for {
        Some(Nowhere::UnknownQuestion) => answer.question = hex(&random::<16>()?),
        Some(Nowhere::UnknownHost) => answer.host = hex(&random::<32>()?),
        None => {}
    }
    let key = match plan.sign_with {
        None if answer.level == Level::Presence.word() => presence_key(device)?,
        None => device.everyday.clone(),
        Some(Signer::Everyday) => device.everyday.clone(),
        Some(Signer::Presence) => presence_key(device)?,
        Some(Signer::Stranger) => Key::new()?,
    };
    sign(&mut answer, &key, plan.mirrored)?;
    match &plan.alter {
        None => {}
        Some(Alter::Question(_)) => {
            answer.question = borrowed
                .question
                .ok_or(Error::Shape("another question to move to"))?;
        }
        Some(Alter::Device(_)) => {
            answer.device = borrowed
                .device
                .ok_or(Error::Shape("another device to move to"))?;
        }
        Some(Alter::Level(level)) => answer.level = level.word().to_owned(),
        Some(Alter::Host) => answer.host = hex(&random::<32>()?),
        Some(Alter::Choice) => {
            // Turns the first choice into another one of the same card.
            let chosen = answer.answers.first().and_then(|a| a.choices.first());
            let other = card
                .parts
                .iter()
                .flat_map(|part| &part.choices)
                .find(|choice| Some(&choice.id) != chosen)
                .ok_or(Error::Shape("a card with two choices"))?;
            answer.answers = vec![PartAnswer {
                choices: vec![other.id.clone()],
                text: None,
            }];
        }
        Some(Alter::Reply) => {
            answer.answers = Vec::new();
            answer.reply = Some("ok".to_owned());
        }
        Some(Alter::Request) => answer.request = hex(&random::<16>()?),
        Some(Alter::Time) => answer.sent_ms += 1,
        Some(Alter::Surface) => answer.surface = "activity".to_owned(),
    }
    Ok(answer)
}
