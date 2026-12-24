//! Small questions about the evidence that several checks ask.

use crate::evidence::{AskFacts, Attempt, DeviceFacts, Episode, Evidence, Span};
use crate::wire::answer::Answer;
use crate::wire::frame::unb64;
use crate::wire::keys::verify;

pub fn episode<'a>(evidence: &'a Evidence, id: &str) -> Option<&'a Episode> {
    evidence.episodes.iter().find(|episode| episode.id == id)
}

pub fn ask<'a>(evidence: &'a Evidence, question: &str) -> Option<&'a AskFacts> {
    evidence.asks.iter().find(|ask| ask.question == question)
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
    matches!(word, "applied" | "unknown" | "lost")
}

/// Answers on this question that did something, by the program's own words. A
/// repeated request only repeats a word; it does nothing.
pub fn effects_on<'a>(
    evidence: &'a Evidence,
    question: &'a str,
) -> impl Iterator<Item = &'a Attempt> {
    attempts_on(evidence, question)
        .filter(|attempt| is_effect(result(attempt)))
        .filter(|attempt| recorded(evidence, attempt).is_none())
}

/// An earlier, finished answer with the same request number, whose result has
/// to come back unchanged. Refusals before step 3 are not remembered: else an
/// attacker could spend the numbers of a real device.
///
/// The contract leaves two things open: whether another device may use the same
/// number, and whether the memory survives a restart. In these cases the
/// program may do either, and what it answered shows what it did.
pub fn recorded<'a>(evidence: &'a Evidence, attempt: &Attempt) -> Option<&'a Attempt> {
    if authorised(evidence, attempt) != Right::Yes {
        return None;
    }
    evidence.attempts.iter().find(|other| {
        other.broken.is_none()
            && other.envelope.request == attempt.envelope.request
            && other.span.before(attempt.span)
            && !matches!(result(other), "" | "malformed" | "unauthorized")
            && authorised(evidence, other) == Right::Yes
            && (must_remember(evidence, other, attempt) || same_verdict(other, attempt))
    })
}

fn must_remember(evidence: &Evidence, first: &Attempt, again: &Attempt) -> bool {
    first.envelope.device == again.envelope.device
        && life_at(evidence, first.span.from) == life_at(evidence, again.span.from)
}

/// The same words about the same question.
pub fn same_verdict(one: &Attempt, other: &Attempt) -> bool {
    let place = |attempt: &Attempt| attempt.verdict.as_ref().and_then(|v| v.question.clone());
    result(one) == result(other) && detail(one) == detail(other) && place(one) == place(other)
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
pub fn life_at(evidence: &Evidence, at: u64) -> usize {
    evidence
        .lives
        .iter()
        .rposition(|life| life.start.from <= at)
        .unwrap_or_default()
}
