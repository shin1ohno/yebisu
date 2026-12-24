//! Cards of real Claude Code dialogs, as the helper built them from recorded
//! hook input and terminals (`fixtures/answer-deck/recorded-cards.json`).
use super::*;
use crate::ask::model::Card;

const CARDS: &str = include_str!("../../fixtures/answer-deck/recorded-cards.json");

fn cards() -> Vec<Arc<Card>> {
    let recorded = serde_json::from_str::<Vec<Value>>(CARDS).unwrap_or_else(|e| panic!("{e}"));
    let cards = recorded.iter().map(|recorded| {
        let id = recorded["id"].as_str().unwrap_or_default();
        let read = slot(&open_document(id, &recorded["card"].to_string()), 1);
        match read.body {
            Body::Open(card) => card,
            other => panic!("{id}: {other:?}"),
        }
    });
    cards.collect()
}

#[test]
fn every_recorded_card_is_read_whole() {
    let cards = cards();
    assert!(cards.len() > 30);
    for card in &cards {
        let name = (&card.question.tool, &card.question.command);
        assert!(card.unknown.is_empty(), "{name:?}: {:?}", card.unknown);
        assert!(card.choices.len() > 1, "{name:?}");
        let judged = card.is_form() || !card.evidence.judged.is_empty();
        assert!(judged, "{name:?}: nothing to judge it by");
        assert!(card.is_form() || card.tell().is_some(), "{name:?}");
    }
}

/// A plain dialog adds nothing to its card, or every card would take two
/// steps; one that warns does.
#[test]
fn only_a_dialog_that_warns_says_more_than_its_card() {
    let mut warned = Vec::new();
    for card in cards() {
        warned.extend(card.terminal_says.clone());
    }
    assert_eq!(
        warned,
        ["A variable in this command can't be checked before it runs"]
    );
}

/// Section 6 of docs/answer-deck-screen.md: if over a third of real cards
/// take two steps, the list of flags is too long.
#[test]
fn few_recorded_cards_are_marked() {
    let cards = cards();
    let marked = cards.iter().filter(|card| !card.flags.is_empty());
    let marked = marked
        .map(|card| (&card.question.command, &card.flags))
        .collect::<Vec<_>>();
    assert!(
        marked.len() * 3 <= cards.len(),
        "{}: {marked:#?}",
        marked.len()
    );
}
