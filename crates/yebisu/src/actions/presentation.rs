//! Shared shortcut presentation for the menu, Settings, and palette.
use super::{Action, Actions, availability::UnavailableReason};
use crate::{shell::night::Screen, terminal_view::TerminalView, text_scale::Step};
use sheprd_commands::Command;

/// Window-level eligibility, shared by every command presentation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct UiContext {
    pub focused: bool,
    pub sidebar_forced: bool,
}

pub(crate) fn apply_context(rows: &mut [Action], context: UiContext) {
    for row in rows {
        let reason = if !context.focused {
            Some(UnavailableReason::Context)
        } else if context.sidebar_forced && row.info.command == Command::ToggleSidebar {
            Some(UnavailableReason::ForcedSidebar)
        } else {
            None
        };
        if let Some(reason) = reason {
            row.available = false;
            row.reason = Some(reason.to_string());
            row.unavailable_reason = Some(reason);
        }
    }
}

pub(crate) fn command_rows(
    terminal: &TerminalView,
    state: &Actions,
    context: UiContext,
) -> Vec<Action> {
    let mut rows = super::catalog_effective(terminal, state, context.focused);
    apply_context(&mut rows, context);
    rows
}

pub(crate) fn key_rows(
    terminal: &TerminalView,
    state: &Actions,
    context: UiContext,
) -> Vec<Action> {
    let mut rows = super::catalog_for_keys(terminal, state, context.focused);
    apply_context(&mut rows, context);
    rows
}

pub(crate) fn shortcut_labels(
    terminal: &TerminalView,
    state: &Actions,
    row: &Action,
) -> Vec<String> {
    if row.info.command == Command::Palette {
        vec!["⌘⇧P".into()]
    } else if let Some(step) = Step::for_command(row.info.command) {
        step.key_labels()
    } else if let Some(screen) = Screen::for_command(row.info.command) {
        vec![screen.keys().into()]
    } else if state.herdr_prefix {
        state.host_shortcut_labels(terminal, row.info.command)
    } else {
        row.shortcuts.iter().map(|key| glyphs(key)).collect()
    }
}

pub(crate) fn glyphs(shortcut: &str) -> String {
    shortcut
        .replace("cmd-", "⌘")
        .replace("ctrl-", "⌃")
        .replace("alt-", "⌥")
        .replace("shift-", "⇧")
        .to_uppercase()
}
