//! Small joints between parts that know each other only as traits: the host
//! record for the hub and the pushes, and this host's terminals for its origin.

use crate::{
    Error, Result, changes,
    hub::{HubRecord, Written},
    origin::{
        Changes, Input, Screen,
        terminal::{self, Pending, Place},
    },
    push::PushRecord,
    record::RecordHandle,
    source::{AgentKey, Right},
    terminals::Terminals,
};
use std::time::Duration;
use yebisu_bell_core::record::Event;

impl HubRecord for RecordHandle {
    fn write(&self, events: Vec<Event>) -> Written<'_> {
        Box::pin(self.append_all(events))
    }
}

impl PushRecord for RecordHandle {
    /// The writer has the whole line or nothing of it, so this may be dropped.
    /// A failure shows in [`RecordHandle::failing`].
    async fn write(&self, event: Event) {
        let _ = self.append(event).await;
    }
}

/// The terminals that Herdr's servers on this host keep, and the working trees
/// of the agents in them.
#[derive(Clone, Debug)]
pub struct HostTerminals(pub Terminals);

impl terminal::Terminals for HostTerminals {
    fn screen(&self, agent: AgentKey, since: Option<u64>, wait: Duration) -> Pending<'_, Screen> {
        Box::pin(async move { self.0.screen(&agent, since, wait).await })
    }

    fn input(&self, agent: AgentKey, input: Input, right: Right) -> Pending<'_, ()> {
        Box::pin(async move { self.0.input(&agent, &input, &right).await })
    }

    fn changes(&self, place: Place) -> Pending<'_, Changes> {
        Box::pin(async move {
            // What the agent itself said is newer than what its terminal knows.
            let folder = place
                .folder
                .or_else(|| place.agent.and_then(|agent| self.0.folder(&agent)))
                .ok_or(Error::Unsupported("nobody knows the folder of this agent"))?;
            let found: Result<Changes> = Ok(changes::of(&folder).await?);
            found
        })
    }
}
