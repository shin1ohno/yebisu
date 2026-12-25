//! Settings › Sidebar besides its density: what moves there and how it opens.
//! Stored with the other two-way choices (`input_options::FIELDS`).
use super::input_options::Field;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SidebarLook {
    /// A ring turns around a working agent's dot.
    pub working_turns: bool,
}

pub(super) const WORKING_AGENTS: Field = Field {
    key: "working_agents",
    off: "still",
    on: "turning",
    default: false,
    get: |values| values.sidebar_look.working_turns,
    set: |values, on| values.sidebar_look.working_turns = on,
};
