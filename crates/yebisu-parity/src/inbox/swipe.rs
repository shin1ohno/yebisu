//! What a swipe on a row does, in the Inbox and in AGENTS.
use super::Row;

/// Which side of the row a swipe opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    /// The side the text starts on: a swipe to the right.
    Leading,
    /// The other side: a swipe to the left.
    Trailing,
}

/// What a swipe or its menu item does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    /// `Inbox::mark_read`.
    MarkRead,
    /// Pin the agent.
    Pin,
    /// Unpin it.
    Unpin,
    /// Send one Esc to the agent, through the `EscGuard`.
    SendEsc,
}

/// The one action of a side. Neither is destructive.
pub fn action(side: Side, row: &Row) -> Action {
    match side {
        Side::Leading if row.unread => Action::MarkRead,
        Side::Leading if row.pinned => Action::Unpin,
        Side::Leading => Action::Pin,
        Side::Trailing => Action::SendEsc,
    }
}
