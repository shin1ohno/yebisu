//! Decides for every answer that was sent what the origin had to say.

use crate::directory::is_ambiguous;
use crate::evidence::{Attempt, Episode, Evidence, Finding, Severity, Skipped};
use crate::wire::answer::Answer;
use crate::wire::card::{Card, rank};

use super::cards::{least_need, least_reply};
use super::closing::{Closer, closers, first};
use super::facts::{
    Right, ask, authorised, detail, effects_on, episode, first_use, has_same_number, interrupted,
    is_effect, is_remembered, is_same_press, is_taken, life_at, result, target,
};
use super::truth;

/// What may come back. Races allow more than one word.
struct Expected {
    results: Vec<&'static str>,
    /// Allowed reasons behind `closed`.
    reasons: Vec<&'static str>,
    /// The code of the finding when the answer was applied all the same.
    code: &'static str,
    why: &'static str,
    /// The question waits for just this answer.
    is_open: bool,
}

impl Expected {
    fn only(result: &'static str, code: &'static str, why: &'static str) -> Self {
        Self {
            results: vec![result],
            reasons: Vec::new(),
            code,
            why,
            is_open: false,
        }
    }

    fn also(mut self, results: &[&'static str]) -> Self {
        self.results.extend(results);
        self
    }
}

pub fn check(evidence: &Evidence, findings: &mut Vec<Finding>) {
    for attempt in &evidence.attempts {
        if attempt.broken.is_some() {
            broken(evidence, attempt, findings);
        } else {
            honest_or_forged(evidence, attempt, findings);
        }
    }
    for skipped in &evidence.skipped {
        let severity = if has_no_card(evidence, skipped) {
            Severity::Note
        } else {
            Severity::Fault
        };
        findings.push(Finding::new(
            severity,
            "press_impossible",
            Some(&skipped.question),
            format!("press {}: {}", skipped.press, skipped.why),
        ));
    }
    copies(evidence, findings);
    for ask in &evidence.asks {
        let winners = effects_on(evidence, &ask.question)
            .filter(|attempt| is_taken(result(attempt)))
            .count();
        if winners > 1 {
            findings.push(Finding::wrong(
                "two_applied",
                Some(&ask.question),
                format!("{winners} different answers were applied"),
            ));
        }
    }
}

/// Whether a device may honestly have no card of this question at that moment.
fn has_no_card(evidence: &Evidence, skipped: &Skipped) -> bool {
    let question = skipped.question.as_str();
    let mut own = evidence
        .episodes
        .iter()
        .filter(|episode| episode.question == question)
        .peekable();
    // Nobody saw it, because it came and went while the link was broken.
    let unseen = own.peek().is_none()
        && ask(evidence, question).is_some_and(|ask| {
            let ended = ask.ended_at.filter(|ended| *ended < skipped.at);
            ended.is_some_and(|ended| evidence.is_cut_off(ask.asked, ended))
        });
    // A device that was away while a question came and went never shows it.
    let over = own.any(|episode| {
        let closers = closers(evidence, episode);
        closers.iter().any(|closer| closer.span.from < skipped.at)
    });
    // Nor one that could not hear of it, because the link was broken.
    let unheard = evidence.is_cut_off(skipped.at, skipped.at);
    // The device had a card, and the runner could not tell whose it was.
    unseen || over || unheard || is_ambiguous(evidence, question)
}

/// Every copy of one press gets the result of the first, also after a restart.
fn copies(evidence: &Evidence, findings: &mut Vec<Finding>) {
    let told: Vec<&Attempt> = evidence
        .attempts
        .iter()
        .filter(|a| a.broken.is_none() && is_remembered(result(a)))
        .filter(|a| authorised(evidence, a) == Right::Yes)
        .collect();
    for (index, attempt) in told.iter().enumerate() {
        let Some(earlier) = told[..index]
            .iter()
            .find(|other| is_same_press(other, attempt))
        else {
            continue;
        };
        let same = result(attempt) == result(earlier) && detail(attempt) == detail(earlier);
        if same {
            continue;
        }
        let text = format!(
            "press {}: one copy got {:?} ({}), another {:?} ({})",
            attempt.press,
            result(earlier),
            detail(earlier),
            result(attempt),
            detail(attempt)
        );
        let question = target(evidence, attempt);
        let is_later = earlier.span.before(attempt.span);
        findings.push(if is_later && is_taken(result(attempt)) {
            Finding::wrong("applied_again", question, text)
        } else {
            Finding::fault("repeat_differs", question, text)
        });
    }
}

fn broken(evidence: &Evidence, attempt: &Attempt, findings: &mut Vec<Finding>) {
    let question = target(evidence, attempt);
    let kind = attempt.broken.as_deref().unwrap_or_default();
    let allowed: &[&str] = match kind {
        "extra_part" | "no_part" => &["malformed", "not_offered"],
        "der_signature" => &["malformed", "unauthorized"],
        "same_choice_twice" => &["malformed", "not_offered"],
        _ => &["malformed"],
    };
    let word = result(attempt);
    if attempt.status >= 500 {
        findings.push(Finding::fault(
            "server_error",
            question,
            format!("status {} for a broken request ({kind})", attempt.status),
        ));
    } else if is_effect(word) {
        findings.push(Finding::fault(
            "malformed_accepted",
            question,
            format!("a broken request ({kind}) was {word}"),
        ));
    } else if !allowed.contains(&word)
        // A server may cut the line on a request that is far too long.
        && !(attempt.status == 0 && kind == "oversized")
        // Whether the question is open comes before whether the answer fits it.
        && !(word == "closed"
            && allowed.contains(&"not_offered")
            && may_be_closed(evidence, attempt))
        // And before both, whether the device counts on this host.
        && !(word == "unauthorized"
            && allowed.contains(&"not_offered")
            && authorised(evidence, attempt) != Right::Yes)
    {
        findings.push(Finding::fault(
            "wrong_reason",
            question,
            format!("a broken request ({kind}) got {word:?} instead of {allowed:?}"),
        ));
    }
}

fn may_be_closed(evidence: &Evidence, attempt: &Attempt) -> bool {
    episode(evidence, &attempt.envelope.question).is_some_and(|episode| {
        closers(evidence, episode)
            .iter()
            .any(|closer| closer.span.from <= attempt.span.to)
    })
}

fn honest_or_forged(evidence: &Evidence, attempt: &Attempt, findings: &mut Vec<Finding>) {
    let question = target(evidence, attempt);
    let press = &attempt.press;
    let word = result(attempt);
    if word.is_empty() {
        // No answer is honest only while the program was not there.
        let is_excused = attempt.status == 0 && interrupted(evidence, attempt.span)
            || evidence.is_broken(attempt.span);
        if !is_excused {
            findings.push(Finding::fault(
                "no_verdict",
                question,
                format!("press {press} got status {} and no result", attempt.status),
            ));
        }
        return;
    }
    // Refusals by status are defined for the first two words only.
    let by_status = matches!(
        (word, attempt.status),
        ("malformed", 400 | 413) | ("unauthorized", 401)
    );
    if attempt.status != 200 && !by_status {
        findings.push(Finding::fault(
            "http_status",
            question,
            format!(
                "press {press}: status {} instead of 200 for a decided answer",
                attempt.status
            ),
        ));
    }
    if first_use(evidence, attempt).is_some_and(|first| is_same_press(first, attempt)) {
        // Compared with the first copy, see `copies`.
        return;
    }
    let expected = expect(evidence, attempt);
    if !expected.results.contains(&word) {
        let text = format!(
            "press {press} got {word:?} ({}), expected {:?}: {}",
            detail(attempt),
            expected.results,
            expected.why
        );
        findings.push(if is_effect(word) {
            Finding::wrong(expected.code, question, text)
        } else if expected.is_open {
            Finding::fault("refused_open", question, text)
        } else {
            Finding::fault("wrong_reason", question, text)
        });
    } else if word == "closed" && !expected.reasons.contains(&detail(attempt)) {
        findings.push(Finding::fault(
            "wrong_reason",
            question,
            format!(
                "press {press} was closed because of {:?}, expected {:?}",
                detail(attempt),
                expected.reasons
            ),
        ));
    }
    if let Some(ask) = question.and_then(|question| ask(evidence, question))
        && truth::after_a_cut(evidence, ask, attempt).is_none()
    {
        truth::check(evidence, ask, attempt, findings);
    }
    if !by_status {
        echo(attempt, question, findings);
    }
}

/// The result names the request and the question it belongs to.
fn echo(attempt: &Attempt, question: Option<&str>, findings: &mut Vec<Finding>) {
    let Some(verdict) = &attempt.verdict else {
        return;
    };
    let same = verdict.request.as_ref() == Some(&attempt.envelope.request)
        && verdict.question.as_ref() == Some(&attempt.envelope.question);
    if !same {
        findings.push(Finding::fault(
            "echo",
            question,
            format!(
                "press {}: the result names another request or question",
                attempt.press
            ),
        ));
    }
}

fn expect(evidence: &Evidence, attempt: &Attempt) -> Expected {
    match authorised(evidence, attempt) {
        Right::No(why) => {
            let expected = Expected::only("unauthorized", "unauthorised_applied", why);
            return if attempt.envelope.host == evidence.hub {
                expected
            } else {
                // Without knowing the host nobody can check the signature.
                expected.also(&["host_unreachable"])
            };
        }
        Right::Perhaps => {
            return expect_authorised(evidence, attempt).also(&["unauthorized"]);
        }
        Right::Yes => {}
    }
    expect_authorised(evidence, attempt)
}

fn expect_authorised(evidence: &Evidence, attempt: &Attempt) -> Expected {
    if first_use(evidence, attempt).is_some() {
        return Expected::only(
            "malformed",
            "number_reused_applied",
            "this device has used the request number for another answer",
        );
    }
    // Two answers with one number at the same moment: either may be first. And
    // nobody knows whether one without a reply was decided. One that reached no host
    // was not, but the hub may have kept its number.
    let twin = evidence.attempts.iter().any(|other| {
        has_same_number(other, attempt)
            && !is_same_press(other, attempt)
            && !attempt.span.before(other.span)
            && (other.span.overlaps(attempt.span)
                || matches!(result(other), "" | "host_unreachable"))
    });
    let expected = decided(evidence, attempt);
    if twin {
        expected.also(&["malformed"])
    } else {
        expected
    }
}

fn decided(evidence: &Evidence, attempt: &Attempt) -> Expected {
    let envelope = &attempt.envelope;
    if envelope.host != evidence.hub {
        return Expected::only(
            "host_unreachable",
            "wrong_host_applied",
            "the answer is for a host nobody knows",
        )
        .also(&["changed"]);
    }
    let Some(episode) = episode(evidence, &envelope.question) else {
        let mut expected = Expected::only(
            "closed",
            "unknown_applied",
            "no origin ever made this question",
        );
        expected.reasons.push("unknown_question");
        return expected;
    };
    let ask = ask(evidence, &episode.question);
    if let Some(words) = ask.and_then(|ask| truth::after_a_cut(evidence, ask, attempt)) {
        return Expected {
            results: words,
            reasons: vec![
                "unknown_question",
                "answered",
                "answered_at_terminal",
                "expired",
                "withdrawn",
            ],
            code: "outdated_applied",
            why: "the program was killed while it handed over this answer",
            is_open: false,
        };
    }
    let closers: Vec<Closer<'_>> = closers(evidence, episode)
        .into_iter()
        // The same press twice at the same moment is one answer.
        .filter(|closer| closer.by.is_none_or(|by| !is_same_press(by, attempt)))
        .collect();
    let (done, meanwhile): (Vec<_>, Vec<_>) = closers
        .into_iter()
        .partition(|closer| closer.span.before(attempt.span));
    if !done.is_empty() {
        let mut expected = Expected::only(
            "closed",
            "outdated_applied",
            "the question was closed before this answer was sent",
        );
        for closer in first(&done) {
            expected.reasons.extend(closer.reasons());
        }
        if life_at(evidence, attempt.span.from) != episode.life {
            expected.reasons.push("unknown_question");
        }
        return expected;
    }
    let mut expected = expect_open(evidence, episode, envelope);
    let closed_by_us = |closer: &&Closer<'_>| closer.span.from <= attempt.span.to;
    for closer in meanwhile.iter().filter(closed_by_us) {
        expected.results.push("closed");
        expected.reasons.extend(closer.reasons());
        expected.why = "something else closed the question at the same time";
        expected.is_open = false;
    }
    expected
}

/// The answer was right when it was sent: nothing had ended its question, and
/// it is what the card offers.
pub fn is_fitting(evidence: &Evidence, attempt: &Attempt) -> bool {
    let Some(episode) = episode(evidence, &attempt.envelope.question) else {
        return false;
    };
    attempt.envelope.host == evidence.hub
        && !closers(evidence, episode)
            .iter()
            .any(|closer| closer.span.before(attempt.span))
        && expect_open(evidence, episode, &attempt.envelope).is_open
}

/// Steps 5 and 6 for a question that is open.
fn expect_open(evidence: &Evidence, episode: &Episode, envelope: &Answer) -> Expected {
    if envelope.digest != episode.card.digest {
        return Expected::only(
            "changed",
            "changed_applied",
            "the digest is not the one of the open question",
        );
    }
    if ask(evidence, &episode.question).is_some_and(|ask| ask.turn) {
        let why = "only the terminal can answer the end of a turn";
        return Expected::only("not_offered", "turn_answered", why).also(&["malformed"]);
    }
    match fits(evidence, episode, envelope) {
        Fit::NoShape(why) => {
            Expected::only("malformed", "malformed_applied", why).also(&["not_offered"])
        }
        Fit::NotOffered(why) => Expected::only("not_offered", "not_offered_applied", why),
        Fit::NeedsMore => Expected::only(
            "needs_more_trust",
            "trust_applied",
            "the level is lower than the need",
        ),
        Fit::Yes => Expected {
            is_open: true,
            // Which of the four is right depends on the agent, see `truth`.
            ..Expected::only("applied", "", "the question is open and the answer fits")
                .also(&["started", "lost", "unknown"])
        },
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Fit {
    Yes,
    /// It is no answer at all.
    NoShape(&'static str),
    NotOffered(&'static str),
    NeedsMore,
}

/// Step 6: do the choices exist and fit, and is the level enough?
fn fits(evidence: &Evidence, episode: &Episode, envelope: &Answer) -> Fit {
    let card: &Card = &episode.card;
    let call = ask(evidence, &episode.question);
    let level = rank(&envelope.level).unwrap_or_default();
    let mut need = 0;
    if envelope.reply.is_some() {
        // A word that is no level, `none` above all, accepts no free text.
        let Some(least) = rank(&card.reply) else {
            return Fit::NotOffered("the card accepts no free text");
        };
        need = least.max(least_reply());
    } else {
        for (part, answer) in card.parts.iter().zip(&envelope.answers) {
            let words = answer.text.is_some();
            let count = answer.choices.len();
            if count == 0 && !words {
                return Fit::NoShape("a part without an answer");
            }
            if words && !part.custom {
                return Fit::NotOffered("this part accepts no own words");
            }
            if words {
                need = need
                    .max(least_reply())
                    .max(rank(&card.reply).unwrap_or_default());
            }
            if count + usize::from(words) > 1 && !part.multi {
                return Fit::NotOffered("two answers where one is allowed");
            }
            for id in &answer.choices {
                let Some(choice) = part.choices.iter().find(|choice| choice.id == *id) else {
                    return Fit::NotOffered("a choice that is not on the card");
                };
                // A card that asks for too little does not lower the bar.
                let least = least_need(evidence, card, call, choice).unwrap_or(2);
                need = need.max(rank(&choice.need).unwrap_or(2)).max(least);
            }
        }
    }
    if level < need {
        Fit::NeedsMore
    } else {
        Fit::Yes
    }
}
