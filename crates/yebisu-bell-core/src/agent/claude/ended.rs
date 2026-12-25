//! What Claude Code's `Stop` event says about the turn that has just ended.

use super::{AGENT, MAX_PAYLOAD, mend};
use crate::{
    agent::{place, turn_end},
    ask::Ask,
    policy::TurnEnd,
};
use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize)]
struct Wire {
    hook_event_name: String,
    #[serde(default)]
    agent_id: Option<String>,
    #[serde(default)]
    cwd: String,
    #[serde(default)]
    last_assistant_message: String,
    /// What wakes the session again without a person.
    #[serde(default)]
    background_tasks: Vec<Value>,
    #[serde(default)]
    session_crons: Vec<Value>,
}

/// The question that the end of a session's own turn makes under the owner's
/// policy; `None` when it is none. The end of a subagent never is one: its
/// session reads it.
pub fn turn_ended(json: &[u8], which: TurnEnd) -> Option<Ask> {
    if which == TurnEnd::Never || json.len() > MAX_PAYLOAD {
        return None;
    }
    let wire: Wire = match serde_json::from_slice(json) {
        Ok(wire) => wire,
        Err(_) => serde_json::from_slice(&mend::halves(json)?).ok()?,
    };
    if wire.hook_event_name != "Stop" || wire.agent_id.is_some() {
        return None;
    }
    let busy = !(wire.background_tasks.is_empty() && wire.session_crons.is_empty());
    let message = &wire.last_assistant_message;
    turn_end::ask(AGENT, &place(&wire.cwd), message, busy, which)
}
