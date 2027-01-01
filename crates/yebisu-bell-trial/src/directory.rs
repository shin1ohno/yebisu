//! Which question of the program belongs to which fake agent. The program is a
//! black box, so the runner finds out as a person would: by the text on the
//! card. Identical texts are told apart because their agents start one after
//! the other and the runner waits for each card.

use crate::book::Book;
use crate::evidence::{Episode, Evidence, Finding};
use crate::wire::card::Card;

const AMBIGUOUS: &str = "card_ambiguous";

/// Whether a card was seen that is this question's or that of an equal one.
pub fn is_ambiguous(evidence: &Evidence, question: &str) -> bool {
    let mut findings = evidence.findings.iter();
    findings
        .any(|finding| finding.code == AMBIGUOUS && finding.question.as_deref() == Some(question))
}

/// Notes a card, wherever it was seen. Returns the schedule's question name.
pub fn observe(book: &Book, card: &Card) -> Option<String> {
    let now = book.now();
    book.with(|evidence| {
        if let Some(known) = evidence.episodes.iter().find(|e| e.id == card.question) {
            let question = known.question.clone();
            if known.card != *card {
                let (code, text) = if known.card.asked_ms == card.asked_ms {
                    ("card_differs", "two different cards for one question")
                } else {
                    ("question_reused", "two questions share one identifier")
                };
                let finding = Finding::fault(code, Some(&question), text);
                evidence.findings.push(finding);
            }
            return Some(question);
        }
        let there = evidence
            .linked
            .as_ref()
            .filter(|there| there.id == card.host);
        let linked = there.is_some();
        let lives = there.map_or(&evidence.lives, |there| &there.lives);
        let life = lives.len().saturating_sub(1);
        let waiting = evidence.asks.iter().filter(|ask| {
            ask.linked == linked
                && ask.ended_at.is_none()
                && !evidence
                    .episodes
                    .iter()
                    .any(|e| e.question == ask.question && e.life == life)
        });
        let waiting: Vec<_> = waiting.collect();
        let on_card = |mark: &str| card.texts().any(|text| text.contains(mark));
        // An agent may have ended before its card came through.
        let late = || {
            evidence.asks.iter().find(|ask| {
                ask.linked == linked
                    && on_card(&ask.mark)
                    && !evidence.episodes.iter().any(|e| e.question == ask.question)
            })
        };
        let fitting = waiting.iter().copied().filter(|ask| on_card(&ask.mark));
        let fitting: Vec<_> = fitting.collect();
        if fitting.len() > 1 {
            // After a restart or a cut, when agents that ask the same come back at
            // the same time. Guessing would make false accusations.
            let note = |question: &String| {
                let text = "a card fits this question and others, and is ignored";
                Finding::note(AMBIGUOUS, Some(question), text)
            };
            let new = fitting
                .iter()
                .map(|ask| &ask.question)
                .filter(|question| !is_ambiguous(evidence, question))
                .map(note);
            let new: Vec<_> = new.collect();
            evidence.findings.extend(new);
            return None;
        }
        let marked = fitting.first().copied();
        let (ask, is_marked) = match (marked.or_else(late), waiting.as_slice()) {
            (Some(ask), _) => (ask, true),
            (None, [only]) => (*only, false),
            _ => {
                evidence.findings.push(Finding::fault(
                    "card_unknown",
                    None,
                    "a card that belongs to no waiting agent",
                ));
                return None;
            }
        };
        let question = ask.question.clone();
        evidence.episodes.push(Episode {
            id: card.question.clone(),
            question: question.clone(),
            seen: now,
            life,
            card: card.clone(),
            marked: is_marked,
            expired: None,
        });
        Some(question)
    })
}

/// The newest question identifier of a question of the schedule.
pub fn current(book: &Book, question: &str) -> Option<Episode> {
    book.with(|evidence| {
        evidence
            .episodes
            .iter()
            .rev()
            .find(|episode| episode.question == question)
            .cloned()
    })
}
