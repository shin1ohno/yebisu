//! Decides for every answer that was sent what the origin had to say.

use crate::evidence::{Attempt, Episode, Evidence, Finding, Severity};
use crate::schedule::Terminal;
use crate::wire::answer::Answer;
use crate::wire::card::{Card, rank};

use super::cards::least_need;
use super::closing::{Closer, closers, first};
use super::facts::{
    Right, ask, authorised, detail, effects_on, episode, interrupted, is_effect, life_at, recorded,
    result, same_verdict, target,
};

/// What may come back. Races allow more than one word.
struct Expected {
    results: Vec<&'static str>,
    /// Allowed reasons behind `closed`.
    reasons: Vec<&'static str>,
    /// The code of the finding when the answer was applied all the same.
    code: &'static str,
    why: &'static str,
}

impl Expected {
    fn only(result: &'static str, code: &'static str, why: &'static str) -> Self {
        Self {
            results: vec![result],
            reasons: Vec::new(),
            code,
            why,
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
        // A device that was away while a question came and went never shows it.
        let over = evidence.episodes.iter().any(|episode| {
            episode.question == skipped.question
                && closers(evidence, episode)
                    .iter()
                    .any(|closer| closer.span.from < skipped.at)
        });
        let severity = if over {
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
    for ask in &evidence.asks {
        let mut winners: Vec<&str> = effects_on(evidence, &ask.question)
            .filter(|attempt| result(attempt) == "applied")
            .map(|attempt| attempt.envelope.request.as_str())
            .collect();
        winners.sort_unstable();
        winners.dedup();
        if winners.len() > 1 {
            findings.push(Finding::wrong(
                "two_applied",
                Some(&ask.question),
                format!("{} different answers were applied", winners.len()),
            ));
        }
    }
}

fn broken(evidence: &Evidence, attempt: &Attempt, findings: &mut Vec<Finding>) {
    let question = target(evidence, attempt);
    let kind = attempt.broken.as_deref().unwrap_or_default();
    let allowed: &[&str] = match kind {
        "extra_part" | "no_part" => &["malformed", "not_offered"],
        "der_signature" => &["malformed", "unauthorized"],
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
    // A server may cut the line on a request that is far too long.
    } else if !allowed.contains(&word) && !(attempt.status == 0 && kind == "oversized") {
        findings.push(Finding::fault(
            "wrong_reason",
            question,
            format!("a broken request ({kind}) got {word:?} instead of {allowed:?}"),
        ));
    }
}

fn honest_or_forged(evidence: &Evidence, attempt: &Attempt, findings: &mut Vec<Finding>) {
    let question = target(evidence, attempt);
    let press = &attempt.press;
    let word = result(attempt);
    if word.is_empty() {
        // No answer is honest only while the program was not there.
        if !(attempt.status == 0 && interrupted(evidence, attempt.span)) {
            findings.push(Finding::fault(
                "no_verdict",
                question,
                format!("press {press} got status {} and no result", attempt.status),
            ));
        }
        return;
    }
    if attempt.status != 200 {
        findings.push(Finding::fault(
            "http_status",
            question,
            format!(
                "press {press}: status {} instead of 200 for a decided answer",
                attempt.status
            ),
        ));
    }
    if let Some(recorded) = recorded(evidence, attempt) {
        repeated(evidence, attempt, recorded, findings);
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
        findings.push(if word == "applied" && expected.code == "applied_unheard" {
            // A false statement, but no answer went astray.
            Finding::fault(expected.code, question, text)
        } else if word == "applied" {
            Finding::wrong(expected.code, question, text)
        } else if expected.results == ["applied"] {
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
    echo(attempt, question, findings);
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

fn repeated(
    evidence: &Evidence,
    attempt: &Attempt,
    recorded: &Attempt,
    findings: &mut Vec<Finding>,
) {
    if same_verdict(attempt, recorded) {
        return;
    }
    let text = format!(
        "press {}: the repeated request got {:?} ({}), the recorded result is {:?} ({})",
        attempt.press,
        result(attempt),
        detail(attempt),
        result(recorded),
        detail(recorded)
    );
    let question = target(evidence, attempt);
    findings.push(if result(attempt) == "applied" {
        Finding::wrong("applied_again", question, text)
    } else {
        Finding::fault("repeat_differs", question, text)
    });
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
    let envelope = &attempt.envelope;
    if envelope.host != evidence.hub {
        let mut expected = Expected::only(
            "host_unreachable",
            "wrong_host_applied",
            "the answer is for a host nobody knows",
        )
        .also(&["closed", "unauthorized"]);
        expected.reasons.push("unknown_question");
        return expected;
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
    let closers: Vec<Closer<'_>> = closers(evidence, episode)
        .into_iter()
        .filter(|closer| closer.by.is_none_or(|by| !std::ptr::eq(by, attempt)))
        .filter(|closer| {
            // The same press twice at the same moment is one answer.
            closer
                .by
                .is_none_or(|by| by.envelope.request != envelope.request)
        })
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
        if attempt_life(evidence, attempt) != episode.life {
            expected.reasons.extend(["expired", "unknown_question"]);
        }
        return expected;
    }
    let mut expected = expect_open(episode, envelope);
    let closed_by_us = |closer: &&Closer<'_>| closer.span.from <= attempt.span.to;
    for closer in meanwhile.iter().filter(closed_by_us) {
        expected.results.extend(["closed", "lost", "unknown"]);
        expected.reasons.extend(closer.reasons());
        expected.why = "something else closed the question at the same time";
    }
    let unheard = ask(evidence, &episode.question)
        .and_then(|ask| ask.terminal)
        .is_some_and(|(how, span)| how == Terminal::Close && span.from <= attempt.span.to);
    if unheard && expected.results.contains(&"applied") {
        expected.results = vec!["lost", "unknown", "closed"];
        expected
            .reasons
            .extend(["answered_at_terminal", "withdrawn"]);
        expected.code = "applied_unheard";
        expected.why = "nobody reads the agent's hook any more";
    }
    expected
}

fn attempt_life(evidence: &Evidence, attempt: &Attempt) -> usize {
    life_at(evidence, attempt.span.from)
}

/// Steps 5 and 6 for a question that is open.
fn expect_open(episode: &Episode, envelope: &Answer) -> Expected {
    if envelope.digest != episode.card.digest {
        return Expected::only(
            "changed",
            "changed_applied",
            "the digest is not the one of the open question",
        );
    }
    match fits(&episode.card, envelope) {
        Fit::NotOffered(why) => Expected::only("not_offered", "not_offered_applied", why),
        Fit::NeedsMore => Expected::only(
            "needs_more_trust",
            "trust_applied",
            "the level is lower than the need",
        ),
        Fit::Yes => Expected::only("applied", "", "the question is open and the answer fits"),
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Fit {
    Yes,
    NotOffered(&'static str),
    NeedsMore,
}

/// Step 6: do the choices exist and fit, and is the level enough?
pub fn fits(card: &Card, envelope: &Answer) -> Fit {
    let level = rank(&envelope.level).unwrap_or_default();
    let mut need = 0;
    if envelope.reply.is_some() {
        // A word that is no level, `none` above all, accepts no free text.
        let Some(least) = rank(&card.reply) else {
            return Fit::NotOffered("the card accepts no free text");
        };
        need = least;
    } else {
        for (part, answer) in card.parts.iter().zip(&envelope.answers) {
            let words = answer.text.is_some();
            if words && !part.custom {
                return Fit::NotOffered("this part accepts no own words");
            }
            if words {
                // Free text needs `unlocked`; the card may ask for more.
                need = need.max(1).max(rank(&card.reply).unwrap_or_default());
            }
            let count = answer.choices.len();
            if count == 0 && !words {
                return Fit::NotOffered("a part without an answer");
            }
            if count + usize::from(words) > 1 && !part.multi {
                return Fit::NotOffered("two answers where one is allowed");
            }
            for id in &answer.choices {
                let Some(choice) = part.choices.iter().find(|choice| choice.id == *id) else {
                    return Fit::NotOffered("a choice that is not on the card");
                };
                // A card that asks for too little does not lower the bar.
                need = need
                    .max(rank(&choice.need).unwrap_or(2))
                    .max(least_need(card, choice).unwrap_or(2));
            }
        }
    }
    if level < need {
        Fit::NeedsMore
    } else {
        Fit::Yes
    }
}
