//! Settings › Sidebar besides its density: what moves there and how it opens.
//! Stored with the other two-way choices (`input_options::FIELDS`).
use super::input_options::Field;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SidebarLook {
    /// A ring turns around a working agent's dot.
    pub working_turns: bool,
    /// The full sidebar opens over the terminals and leaves their size alone.
    pub opens_over: bool,
}

pub(super) const OPEN_SIDEBAR: Field = Field {
    key: "open_sidebar",
    off: "beside",
    on: "over",
    default: false,
    get: |values| values.sidebar_look.opens_over,
    set: |values, on| values.sidebar_look.opens_over = on,
};

pub(super) const WORKING_AGENTS: Field = Field {
    key: "working_agents",
    off: "still",
    on: "turning",
    default: false,
    get: |values| values.sidebar_look.working_turns,
    set: |values, on| values.sidebar_look.working_turns = on,
};
