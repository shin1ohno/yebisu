//! Turns what an adapter asks into a card. An adapter's mistake must cost the
//! owner the buttons, not the notice.

use std::sync::Arc;
use yebisu_bell_core::{
    Result,
    ask::{Ask, MAX_EVIDENCE, Stamp},
    card::{Card, Effect, Kind, Part, Reply},
    text,
    trust::Level,
};

pub(super) struct Admitted {
    pub card: Card,
    /// The text behind `card.evidence`.
    pub evidence: Arc<str>,
    /// Whether any answer from a device can fit the card.
    pub answerable: bool,
}

/// `takes_answers` is false when nothing could carry an answer to the agent;
/// the card then offers none.
pub(super) fn admit(mut ask: Ask, takes_answers: bool, stamp: Stamp<'_>) -> Result<Admitted> {
    let (evidence, cut) = text::cut(&text::clean(&ask.evidence), MAX_EVIDENCE);
    ask.evidence = evidence;
    // Approving a plan runs nothing: every later call still asks.
    if cut && ask.kind != Kind::Plan {
        for choice in ask.parts.iter_mut().flat_map(|part| &mut part.choices) {
            if matches!(choice.effect, Effect::Allow | Effect::AllowMore) {
                choice.need = Level::Presence;
            }
        }
    }
    if !takes_answers || !answerable(ask.reply, &ask.parts) {
        unanswerable(&mut ask);
    }
    let evidence: Arc<str> = ask.evidence.as_str().into();
    let card = match ask.clone().into_card(stamp) {
        Ok(card) => card,
        // The contract cannot hold these choices. The owner still learns that
        // an agent waits, and answers at the terminal.
        Err(_) => {
            unanswerable(&mut ask);
            ask.parts = vec![Part {
                header: String::new(),
                text: String::new(),
                multi: false,
                custom: false,
                choices: Vec::new(),
            }];
            ask.into_card(stamp)?
        }
    };
    Ok(Admitted {
        answerable: answerable(card.reply, &card.parts),
        card,
        evidence,
    })
}

/// Whether some answer fits: words for the whole question, or one for each part.
/// Buttons that every press would find refused are worse than none.
fn answerable(reply: Reply, parts: &[Part]) -> bool {
    let takes_one = |part: &Part| part.custom || !part.choices.is_empty();
    reply != Reply::None || (!parts.is_empty() && parts.iter().all(takes_one))
}

fn unanswerable(ask: &mut Ask) {
    ask.reply = Reply::None;
    for part in &mut ask.parts {
        part.custom = false;
        part.choices.clear();
    }
}

#[cfg(test)]
mod tests;
