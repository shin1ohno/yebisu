//! What this host has told its hub, or would have: the content of the next
//! snapshot. Events are taken in whether or not there is a link, so the origin
//! never has to know.

use crate::origin::OriginEvent;
use yebisu_bell_core::{card::Card, fleet::Agent, id::Epoch};

#[derive(Debug, Default)]
pub(super) struct Mirror(Option<View>);

#[derive(Debug)]
struct View {
    name: String,
    epoch: Epoch,
    cards: Vec<Card>,
    agents: Vec<Agent>,
}

impl Mirror {
    pub(super) fn take(&mut self, event: &OriginEvent) {
        if let OriginEvent::Snapshot {
            name,
            epoch,
            cards,
            agents,
        } = event
        {
            self.0 = Some(View {
                name: name.clone(),
                epoch: *epoch,
                cards: cards.clone(),
                agents: agents.clone(),
            });
        }
        // The origin's first event is a snapshot.
        let Some(view) = &mut self.0 else { return };
        match event {
            OriginEvent::Snapshot { .. } => {}
            OriginEvent::Asked { card, .. } => view.cards.push((**card).clone()),
            OriginEvent::Closed { question, .. } => {
                view.cards.retain(|card| &card.question != question);
            }
            OriginEvent::Agents(agents) => view.agents.clone_from(agents),
        }
    }

    pub(super) fn snapshot(&self) -> Option<OriginEvent> {
        self.0.as_ref().map(|view| OriginEvent::Snapshot {
            name: view.name.clone(),
            epoch: view.epoch,
            cards: view.cards.clone(),
            agents: view.agents.clone(),
        })
    }

    pub(super) fn agents(&self) -> &[Agent] {
        self.0.as_ref().map_or(&[], |view| &view.agents)
    }

    pub(super) fn cards(&self) -> &[Card] {
        self.0.as_ref().map_or(&[], |view| &view.cards)
    }
}
