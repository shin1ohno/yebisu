//! Which requests were told already. One and the same can be told several times:
//! it ends for the devices when any terminal leaves, or the connection breaks,
//! and comes back while its agent still waits. The person was alerted once.

use super::{Episode, wire::Id};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, PoisonError},
};
use yebisu_bell_core::agent::codex::Request;

/// Requests remembered, the newest ones: twice as many as can wait at once.
const MAX_TOLD: usize = 256;

#[derive(Debug, PartialEq, Eq)]
struct Name {
    id: Id,
    thread: String,
    turn: String,
    item: String,
}

/// Shared by all connections.
#[derive(Clone, Debug, Default)]
pub(super) struct Told(Arc<Mutex<VecDeque<(Name, Episode)>>>);

impl Told {
    /// Notes that a request is told as `episode`, and returns the episode as which
    /// it was told last.
    pub(super) fn as_episode(
        &self,
        id: &Id,
        request: &Request,
        episode: Episode,
    ) -> Option<Episode> {
        let name = Name {
            id: id.clone(),
            thread: request.thread.clone(),
            turn: request.turn.clone(),
            item: request.item.clone(),
        };
        let mut told = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let before = told.iter().position(|(known, _)| *known == name);
        let before = before.and_then(|at| told.remove(at));
        told.push_back((name, episode));
        if told.len() > MAX_TOLD {
            told.pop_front();
        }
        before.map(|(_, episode)| episode)
    }
}
