//! Cutting a reply to its size limit. What is left out is always the least
//! urgent, and the reply says that something is missing.

use super::reply::{Refusal, Reply, json};
use crate::origin::Changes;
use serde::Serialize;
use yebisu_bell_core::fleet::{AgentState, State};

/// The newest questions that go before all others: the phone rang for them just
/// now, and its owner is looking for them.
const NEWEST: usize = 8;

#[derive(Serialize)]
struct StateReply<'a> {
    #[serde(flatten)]
    state: &'a State,
    /// Something was left out to fit. A question that is missing is still open.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    cut: bool,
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

/// The state in at most `limit` bytes. Questions come first: the newest few, then
/// those that have waited longest. Agents have up to a quarter for themselves,
/// those that wait or work before the rest. What was decided recently is last.
pub(super) fn state(mut state: State, limit: usize) -> Reply {
    let whole = StateReply {
        state: &state,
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
    let mut older = std::mem::take(&mut state.cards);
    let mut cards = older.split_off(older.len().saturating_sub(NEWEST));
    cards.reverse();
    cards.append(&mut older);
    let mut recent = std::mem::take(&mut state.recent);
    let frame = StateReply {
        state: &state,
        cut: true,
    };
    let mut room = limit.saturating_sub(size(&frame)?);
    let mut wanted: Vec<_> = agents
        .into_iter()
        .enumerate()
        .flat_map(|(host, agents)| agents.into_iter().map(move |agent| (host, agent)))
        .collect();
    wanted.sort_by_key(|(_, agent)| match agent.state {
        AgentState::Waiting => 0,
        AgentState::Working => 1,
        AgentState::Finished => 2,
        AgentState::Idle | AgentState::Unknown => 3,
    });
    // Its place in the list costs a few bytes more here than in the reply.
    let reserved = size(&wanted)?.min(limit / 4).min(room);
    room -= reserved;
    keep(&mut cards, &mut room)?;
    cards.sort_by_key(|card| (card.asked_ms, card.question));
    room += reserved;
    keep(&mut wanted, &mut room)?;
    keep(&mut recent, &mut room)?;
    state.cards = cards;
    state.recent = recent;
    for (host, agent) in wanted {
        if let Some(host) = state.hosts.get_mut(host) {
            host.agents.push(agent);
        }
    }
    let reply = StateReply {
        state: &state,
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
