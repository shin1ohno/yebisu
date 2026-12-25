//! Which question of the program belongs to which fake agent. The program is a
//! black box, so the runner finds out as a person would: by the text on the
//! card. Identical texts are told apart because their agents start one after
//! the other and the runner waits for each card.

use crate::book::Book;
use crate::evidence::{Episode, Finding};
use crate::wire::card::Card;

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
        let mut fitting = waiting.iter().copied().filter(|ask| on_card(&ask.mark));
        let marked = fitting.next();
        if fitting.next().is_some() {
            // Only after a restart: agents that ask the same came back at the
            // same time. Guessing would make false accusations.
            evidence.findings.push(Finding::note(
                "card_ambiguous",
                None,
                "a card fits several waiting agents and is ignored",
            ));
            return None;
        }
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
