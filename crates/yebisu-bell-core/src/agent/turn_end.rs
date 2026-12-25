//! Whether the message that ends a turn waits for the person, and the question
//! that the devices show then.
//!
//! The judge reads prose, so it can only be careful: what it takes for a
//! question makes a phone ring, and what it misses waits at the terminal as if
//! this program were not installed. It looks at the end of the message alone,
//! at Japanese and English turns of phrase, and at a question mark in any other
//! language. Text of others, in code and in quotation marks, asks nobody.

mod phrases;
mod prose;

use crate::{
    ask::Ask,
    card::{Kind, MAX_BODY, Reply},
    policy::TurnEnd,
    text,
};
use prose::Ending;

const TITLE: &str = "質問";
/// The title when the owner wants to hear of every end of a turn.
const OVER: &str = "作業が一区切り";
/// Room for the mark that something stands before the part that is shown.
const MORE: &str = "…\n";

/// Whether `message` ends by asking the person something.
pub fn asks(message: &str) -> bool {
    let ending = Ending::of(message);
    if !ending.items.is_empty() {
        // A list of open points, or of things to choose from.
        let last = ending.items.last().is_some_and(|item| phrases::asks(item));
        return last || phrases::offers(&ending.lead);
    }
    phrases::asks(&ending.lead)
}

/// The question that the end of a turn makes; `None` when it is none. `busy`
/// says that the agent goes on by itself when something in the background ends.
pub fn ask(agent: &str, place: &str, message: &str, busy: bool, which: TurnEnd) -> Option<Ask> {
    let asks = asks(message);
    let shown = match which {
        TurnEnd::Never => false,
        TurnEnd::Questions => asks,
        // One that goes on by itself waits for nobody.
        TurnEnd::Always => asks || !busy,
    };
    shown.then(|| Ask {
        agent: agent.to_owned(),
        place: place.to_owned(),
        kind: Kind::Text,
        title: if asks { TITLE } else { OVER }.to_owned(),
        body: end(message),
        parts: Vec::new(),
        // No way to the agent is bound to this very turn (docs/bell-contract.md).
        reply: Reply::None,
        evidence: message.to_owned(),
    })
}

/// The last paragraphs that fit on a card.
fn end(message: &str) -> String {
    let message = text::clean(message);
    let message = message.trim();
    if message.len() <= MAX_BODY {
        return message.to_owned();
    }
    let room = MAX_BODY - MORE.len();
    let part = &message[message.ceil_char_boundary(message.len() - room)..];
    // From a paragraph on, else from a line, unless that leaves almost nothing.
    let start = ["\n\n", "\n"].iter().find_map(|gap| {
        let at = part.find(gap)? + gap.len();
        (part.len() - at >= room / 3).then_some(at)
    });
    let part = part[start.unwrap_or(0)..].trim_start();
    format!("{MORE}{part}")
}
