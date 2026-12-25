//! Commands that move between Herdr 2 panes right after one that changes
//! them. The worker still has the change to do, so what is drawn says
//! nothing about where the move leads: the worker resolves it in order.
use super::Actions;
use crate::{
    app::Smoke,
    core::{Command as CoreCommand, pane_tree::PaneStep},
    terminal_view::TerminalView,
};
use sheprd_commands::Command;

/// The pane step of a focus command.
pub(crate) fn step(command: Command) -> Option<PaneStep> {
    use Command::*;
    match command {
        NextPane => Some(PaneStep::Next),
        PreviousPane => Some(PaneStep::Previous),
        FocusLeft | FocusRight | FocusUp | FocusDown => {
            super::direction(command).map(PaneStep::Toward)
        }
        _ => None,
    }
}

/// Whether `command` changes the panes, their places or which one is focused.
pub(crate) fn changes_panes(command: &CoreCommand) -> bool {
    matches!(
        command,
        CoreCommand::Split
            | CoreCommand::SplitInDirection(_)
            | CoreCommand::ClosePane(_)
            | CoreCommand::CloseTerminal(_)
            | CoreCommand::CloseTab(_)
            | CoreCommand::CloseTabHiding { .. }
            | CoreCommand::Move { .. }
            | CoreCommand::Orientation
            | CoreCommand::SelectDocSpace(_)
            | CoreCommand::Focus(_)
            | CoreCommand::FocusPane(_)
            | CoreCommand::FocusAddress(_)
            | CoreCommand::SelectTab(_)
    )
}

fn drawn_publication(terminal: &TerminalView) -> (u64, u64) {
    (terminal.link.generation, terminal.live.input_epoch)
}

/// Whether `command` follows a pane change the drawn publication does not
/// show yet, so only the worker can tell where it leads.
pub(crate) fn follows_pane_change(
    terminal: &TerminalView,
    actions: &Actions,
    command: Command,
) -> bool {
    terminal.core_mode
        && terminal.live.connected
        && step(command).is_some()
        && actions.panes_changing == Some(drawn_publication(terminal))
}

impl Smoke {
    /// A change of the panes went to the worker while this publication is
    /// drawn.
    pub(crate) fn note_pane_change(&mut self) {
        self.actions.panes_changing = Some(drawn_publication(&self.terminal));
    }
}
