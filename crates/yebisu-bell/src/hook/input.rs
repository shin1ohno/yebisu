//! What the agent writes to the hook's stdin.

use super::{
    wait::Wait,
    wire::{self, MAX_PAYLOAD, PERMISSION_REQUEST},
};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use std::time::Instant;

/// The complete, still unread JSON of one hook call.
#[derive(Debug)]
pub struct Input(Vec<u8>);

/// The fields that say which question an event belongs to. Prompts and tool
/// results are left out: they are not needed and never leave the client.
#[derive(Debug, Serialize, Deserialize)]
struct Fields<'a> {
    hook_event_name: String,
    #[serde(borrow, default, skip_serializing_if = "Option::is_none")]
    session_id: Option<&'a RawValue>,
    #[serde(borrow, default, skip_serializing_if = "Option::is_none")]
    agent_id: Option<&'a RawValue>,
    #[serde(borrow, default, skip_serializing_if = "Option::is_none")]
    prompt_id: Option<&'a RawValue>,
    #[serde(borrow, default, skip_serializing_if = "Option::is_none")]
    tool_use_id: Option<&'a RawValue>,
    #[serde(borrow, default, skip_serializing_if = "Option::is_none")]
    tool_name: Option<&'a RawValue>,
    #[serde(borrow, default, skip_serializing_if = "Option::is_none")]
    tool_input: Option<&'a RawValue>,
}

impl Input {
    pub fn read(wait: &Wait, until: Instant) -> Option<Self> {
        wait.input(MAX_PAYLOAD, until).map(Self)
    }

    fn fields(&self) -> Option<Fields<'_>> {
        wire::parse(&self.0)
    }

    pub fn event(&self) -> Option<String> {
        self.fields().map(|fields| fields.hook_event_name)
    }

    pub fn is_question(&self) -> bool {
        self.event()
            .is_some_and(|event| event == PERMISSION_REQUEST)
    }

    /// Whether a subagent asks. Its dialog appears only after the hook has
    /// ended (measured), so every moment of waiting hides it.
    pub fn is_hidden(&self) -> bool {
        self.fields().is_none_or(|fields| fields.agent_id.is_some())
    }

    /// What the listener needs of it.
    pub fn payload(&self) -> Option<Box<RawValue>> {
        let fields = self.fields()?;
        if fields.hook_event_name == PERMISSION_REQUEST {
            serde_json::from_slice(&self.0).ok()
        } else {
            serde_json::value::to_raw_value(&fields).ok()
        }
    }
}
