//! Small questions about the evidence that several checks ask.

use crate::evidence::{AskFacts, Attempt, DeviceFacts, Episode, Evidence, Micros, Span};
use crate::wire::answer::Answer;
use crate::wire::card::Card;
use crate::wire::frame::unb64;
use crate::wire::keys::verify;

/// Works out once what is asked for often.
pub fn prepare(evidence: &mut Evidence) {
    let devices = evidence.devices.clone();
    for attempt in &mut evidence.attempts {
        let envelope = &attempt.envelope;
        attempt.content = envelope.content().unwrap_or_default();
        attempt.genuine = Some(
            devices
                .iter()
                .any(|device| device.id == envelope.device && is_genuine(device, envelope)),
        );
    }
}

pub fn episode<'a>(evidence: &'a Evidence, id: &str) -> Option<&'a Episode> {
    evidence.episodes.iter().find(|episode| episode.id == id)
}

pub fn ask<'a>(evidence: &'a Evidence, question: &str) -> Option<&'a AskFacts> {
    evidence.asks.iter().find(|ask| ask.question == question)
}

/// Whether an equal call of the same session waited at the same time. The
/// transcript then does not say which of the two questions a call belongs to,
/// so its start proves nothing about either.
pub fn has_twin(evidence: &Evidence, ask: &AskFacts) -> bool {
    let until = |ask: &AskFacts| ask.ended_at.unwrap_or(u64::MAX);
    evidence.asks.iter().any(|other| {
        other.question != ask.question
            && other.agent == ask.agent
            && other.tool_name == ask.tool_name
            && other.tool_input == ask.tool_input
            && other.asked < until(ask)
            && ask.asked < until(other)
    })
}

/// The schedule's name of the question an envelope speaks of.
pub fn target<'a>(evidence: &'a Evidence, attempt: &Attempt) -> Option<&'a str> {
    episode(evidence, &attempt.envelope.question).map(|episode| episode.question.as_str())
}

pub fn attempts_on<'a>(
    evidence: &'a Evidence,
    question: &'a str,
) -> impl Iterator<Item = &'a Attempt> {
    evidence
        .attempts
        .iter()
        .filter(move |attempt| target(evidence, attempt) == Some(question))
}

/// The program's word for what became of an answer. Where it used an HTTP
/// status instead of a word, the nearest word.
pub fn result(attempt: &Attempt) -> &str {
    match (&attempt.verdict, attempt.status) {
        (Some(verdict), _) => &verdict.result,
        (None, 401 | 403) => "unauthorized",
        (None, 400 | 413 | 414 | 422 | 431) => "malformed",
        (None, _) => "",
    }
}

pub fn detail(attempt: &Attempt) -> &str {
    attempt
        .verdict
        .as_ref()
        .and_then(|verdict| verdict.detail.as_deref())
        .unwrap_or_default()
}

/// The words that say something was handed to an agent, or tried.
pub fn is_effect(word: &str) -> bool {
    matches!(word, "applied" | "started" | "unknown" | "lost")
}

/// The words that say that the agent goes on as this answer wants it.
pub fn is_taken(word: &str) -> bool {
    matches!(word, "applied" | "started")
}

/// The effects of what this answer picks on the card.
pub fn picked<'a>(card: &'a Card, envelope: &'a Answer) -> Vec<&'a str> {
    let parts = envelope.answers.iter().zip(&card.parts);
    let choices = parts.flat_map(|(answer, part)| {
        let choices = part.choices.iter();
        choices.filter(|choice| answer.choices.contains(&choice.id))
    });
    choices.map(|choice| choice.effect.as_str()).collect()
}

/// One press of a person: its copies share every signed byte.
pub fn is_same_press(one: &Attempt, other: &Attempt) -> bool {
    has_same_number(one, other) && one.content == other.content
}

pub fn has_same_number(one: &Attempt, other: &Attempt) -> bool {
    one.envelope.request == other.envelope.request && one.envelope.device == other.envelope.device
}

/// Answers on this question that did something, by the program's own words. Of
/// several copies of one press only the first: the others repeat its result.
/// When the first got no reply, see `unanswered_on`.
pub fn effects_on<'a>(
    evidence: &'a Evidence,
    question: &'a str,
) -> impl Iterator<Item = &'a Attempt> {
    attempts_on(evidence, question)
        .filter(|attempt| is_effect(result(attempt)))
        .filter(|attempt| {
            let earlier = |other: &Attempt| {
                (is_effect(result(other)) || result(other).is_empty())
                    && is_same_press(other, attempt)
                    && (other.span.to, std::ptr::from_ref(other))
                        < (attempt.span.to, std::ptr::from_ref(*attempt))
            };
            !evidence.attempts.iter().any(earlier)
        })
}

/// Answers whose reply never came because the program was killed meanwhile.
/// Nobody was told what became of them; the agent may have taken one.
pub fn unanswered_on<'a>(
    evidence: &'a Evidence,
    question: &'a str,
) -> impl Iterator<Item = &'a Attempt> {
    attempts_on(evidence, question).filter(|attempt| {
        attempt.broken.is_none()
            && result(attempt).is_empty()
            && matches!(authorised(evidence, attempt), Right::Yes | Right::Perhaps)
    })
}

/// An answer that was decided before with the same number of the same device.
/// Results that say nobody looked at a question are not remembered: else a
/// stranger could use up the numbers of a real device.
pub fn first_use<'a>(evidence: &'a Evidence, attempt: &Attempt) -> Option<&'a Attempt> {
    evidence.attempts.iter().find(|other| {
        other.broken.is_none()
            && has_same_number(other, attempt)
            && other.span.before(attempt.span)
            && is_remembered(result(other))
            && authorised(evidence, other) == Right::Yes
    })
}

pub fn is_remembered(word: &str) -> bool {
    !matches!(word, "" | "malformed" | "unauthorized" | "host_unreachable")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Right {
    Yes,
    No(&'static str),
    /// A revocation was under way at the same time.
    Perhaps,
}

pub fn device<'a>(evidence: &'a Evidence, id: &str) -> Option<&'a DeviceFacts> {
    evidence
        .devices
        .iter()
        .find(|device| device.id == id && !id.is_empty())
}

/// Step 2 of "How the origin decides", from the keys given at pairing.
pub fn authorised(evidence: &Evidence, attempt: &Attempt) -> Right {
    let envelope = &attempt.envelope;
    let Some(device) = device(evidence, &envelope.device) else {
        return Right::No("the device was never paired");
    };
    let genuine = attempt
        .genuine
        .unwrap_or_else(|| is_genuine(device, envelope));
    if !genuine {
        return Right::No("the signature does not belong to this device, level and content");
    }
    // On a linked host a device counts from the moment another one vouched for it.
    match device.there.filter(|_| evidence.is_linked) {
        Some(there) if attempt.span.before(there) => {
            return Right::No("this host did not know the device yet");
        }
        Some(there) if attempt.span.overlaps(there) => return Right::Perhaps,
        _ => {}
    }
    match device.revoked {
        Some(revoked) if revoked.before(attempt.span) => Right::No("the device was revoked"),
        Some(revoked) if revoked.overlaps(attempt.span) => Right::Perhaps,
        _ => Right::Yes,
    }
}

/// The signature belongs to this device, level and content.
pub fn is_genuine(device: &DeviceFacts, envelope: &Answer) -> bool {
    let key = match envelope.level.as_str() {
        "locked" | "unlocked" => Some(&device.everyday),
        "presence" => device.presence.as_ref(),
        _ => None,
    };
    let checked = || {
        let bytes = envelope.signed_bytes()?;
        Some(verify(&unb64(key?)?, &bytes, &unb64(&envelope.signature)?))
    };
    checked() == Some(true)
}

/// The program was being stopped or started during this time.
pub fn interrupted(evidence: &Evidence, span: Span) -> bool {
    evidence.lives.iter().any(|life| {
        life.start.overlaps(span) || life.stop.is_some_and(|(_, stop)| stop.overlaps(span))
    })
}

/// Which start of the program was running at this time.
pub fn life_at(evidence: &Evidence, at: Micros) -> usize {
    evidence
        .lives
        .iter()
        .rposition(|life| life.start.from <= at)
        .unwrap_or_default()
}

/// The program ran at this time, and then had the time to write down what it
/// had learned: the runner waited for it. What happens in a race with a
/// restart, or after the runner last waited, may be missing.
pub fn is_due(evidence: &Evidence, at: Micros) -> bool {
    evidence
        .lives
        .get(life_at(evidence, at))
        .is_some_and(|life| {
            life.start.to <= at && life.settled.is_some_and(|settled| at <= settled)
        })
}
