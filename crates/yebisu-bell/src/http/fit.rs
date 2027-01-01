//! Cutting a reply to its size limit. What is left out is always the least
//! urgent, and the reply says that something is missing.

use super::reply::{Refusal, Reply, json};
use crate::origin::Changes;
use serde::Serialize;
use std::collections::HashMap;
use yebisu_bell_core::{
    card::Card,
    fleet::{Agent, AgentState, State},
    id::DeviceId,
    trust::DeviceKeys,
};

/// The newest questions of a host that go before its others: the phone rang for
/// them just now, and its owner is looking for them.
const NEWEST: usize = 8;

#[derive(Serialize)]
struct StateReply<'a> {
    #[serde(flatten)]
    state: &'a State,
    /// For a phone: the watches it enrolled that are still paired.
    #[serde(skip_serializing_if = "Option::is_none")]
    watches: Option<&'a [Watch]>,
    /// Something was left out to fit. A question that is missing is still open.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    cut: bool,
}

/// A watch, as far as its iPhone has to recognise it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(super) struct Watch {
    pub(super) device: DeviceId,
    pub(super) keys: DeviceKeys,
}

/// How long `value` is as JSON, with the comma that follows it in a list.
fn size(value: &impl Serialize) -> Result<usize, Refusal> {
    let bytes = serde_json::to_vec(value).map_err(|_| Refusal::MALFORMED)?;
    Ok(bytes.len() + 1)
}

/// Keeps as many of `items` as fit into `room`, in order, and takes their size
/// off it. Returns whether all of them did.
fn keep<T: Serialize>(items: &mut Vec<T>, room: &mut usize) -> Result<bool, Refusal> {
    let mut kept = 0;
    for item in items.iter() {
        match room.checked_sub(size(item)?) {
            Some(left) => *room = left,
            None => break,
        }
        kept += 1;
    }
    let all = kept == items.len();
    items.truncate(kept);
    Ok(all)
}

/// Keeps what fits into `room` of lists that belong to different hosts. The one
/// that has got the least so far is next, so none can push out the others,
/// however much it has or whatever it says about it. Each list is in the order
/// in which it is to be kept; a host is done with the first that does not fit.
fn share<T: Serialize>(lists: Vec<Vec<T>>, room: &mut usize) -> Result<Vec<Vec<T>>, Refusal> {
    let mut kept: Vec<Vec<T>> = lists.iter().map(|_| Vec::new()).collect();
    let mut left: Vec<_> = lists
        .into_iter()
        .enumerate()
        .map(|(host, list)| (0_usize, host, list.into_iter()))
        .collect();
    while let Some(next) = (0..left.len()).min_by_key(|at| (left[*at].0, left[*at].1)) {
        let (got, host, list) = &mut left[next];
        let fits = match list.next() {
            Some(item) => {
                let size = size(&item)?;
                let fits = size <= *room;
                if fits {
                    *room -= size;
                    *got += size;
                    kept[*host].push(item);
                }
                fits
            }
            None => false,
        };
        if !fits {
            left.swap_remove(next);
        }
    }
    Ok(kept)
}

/// The state in at most `limit` bytes. Questions come first: the newest few of
/// each host, then those that have waited longest. Agents have up to a quarter
/// for themselves, those that wait or work before the rest. What was decided
/// recently is last. Every host gets as much of the room as the others.
pub(super) fn state(mut state: State, watches: Option<&[Watch]>, limit: usize) -> Reply {
    let whole = StateReply {
        state: &state,
        watches,
        cut: false,
    };
    if size(&whole)? <= limit {
        return json(&whole, limit);
    }
    let agents: Vec<_> = state
        .hosts
        .iter_mut()
        .map(|host| std::mem::take(&mut host.agents))
        .collect();
    // They are in the order in which they were asked.
    let mut order = HashMap::new();
    let mut cards: Vec<Vec<Card>> = state.hosts.iter().map(|_| Vec::new()).collect();
    for (at, card) in std::mem::take(&mut state.cards).into_iter().enumerate() {
        order.insert(card.question, at);
        let host = state.hosts.iter().position(|host| host.host == card.host);
        if let Some(cards) = host.and_then(|host| cards.get_mut(host)) {
            cards.push(card);
        }
    }
    for cards in &mut cards {
        let mut newest = cards.split_off(cards.len().saturating_sub(NEWEST));
        newest.reverse();
        newest.append(cards);
        *cards = newest;
    }
    let mut recent = std::mem::take(&mut state.recent);
    let frame = StateReply {
        state: &state,
        watches,
        cut: true,
    };
    let mut room = limit.saturating_sub(size(&frame)?);
    let mut wanted: Vec<Vec<Agent>> = agents;
    for agents in &mut wanted {
        agents.sort_by_key(|agent| match agent.state {
            AgentState::Waiting => 0,
            AgentState::Working => 1,
            AgentState::Finished => 2,
            AgentState::Idle | AgentState::Unknown => 3,
        });
    }
    // The brackets cost a few bytes more here than in the reply.
    let reserved = size(&wanted)?.min(limit / 4).min(room);
    room -= reserved;
    let mut cards: Vec<Card> = share(cards, &mut room)?.into_iter().flatten().collect();
    cards.sort_by_key(|card| order.get(&card.question).copied());
    room += reserved;
    let wanted = share(wanted, &mut room)?;
    keep(&mut recent, &mut room)?;
    state.cards = cards;
    state.recent = recent;
    for (host, agents) in state.hosts.iter_mut().zip(wanted) {
        host.agents = agents;
    }
    let reply = StateReply {
        state: &state,
        watches,
        cut: true,
    };
    json(&reply, limit)
}

#[derive(Serialize)]
struct ChangesReply<'a> {
    v: u8,
    #[serde(flatten)]
    changes: &'a Changes,
}

/// The changes in at most `limit` bytes: first the list of files, then their
/// lines, file by file.
pub(super) fn changes(mut changes: Changes, limit: usize) -> Reply {
    let whole = ChangesReply {
        v: 1,
        changes: &changes,
    };
    if size(&whole)? <= limit {
        return json(&whole, limit);
    }
    changes.truncated = true;
    let mut files = std::mem::take(&mut changes.files);
    let lines: Vec<_> = files
        .iter_mut()
        .map(|file| (file.truncated, std::mem::take(&mut file.lines)))
        .collect();
    let mut room = limit.saturating_sub(size(&ChangesReply {
        v: 1,
        changes: &changes,
    })?);
    // `true` is shorter than `false`, so marking a file later never costs room.
    keep(&mut files, &mut room)?;
    for (file, (truncated, mut lines)) in files.iter_mut().zip(lines) {
        file.truncated = !keep(&mut lines, &mut room)? || truncated;
        file.lines = lines;
    }
    changes.files = files;
    json(
        &ChangesReply {
            v: 1,
            changes: &changes,
        },
        limit,
    )
}

#[cfg(test)]
#[path = "fit_tests.rs"]
mod tests;
