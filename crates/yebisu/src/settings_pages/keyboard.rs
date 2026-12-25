//! Read-only supported shortcut catalog and the persisted terminal priority.

use crate::{
    actions::{self, Actions, HELP_SHORTCUT, SETTINGS_SHORTCUT},
    settings::Values,
    terminal_view::TerminalView,
    text_scale::Step,
};
use sheprd_commands::Command;

/// Why ⌘C and ⌘V do nothing in the app under terminal priority.
const SENT_TO_PROGRAM: &str = "sent to the program";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ShortcutRow {
    pub command_id: Option<&'static str>,
    pub label: String,
    pub shortcuts: Vec<String>,
    pub available: bool,
    pub reason: Option<String>,
    pub shortcut_eligible: bool,
}

#[cfg(test)]
pub(crate) fn shortcut_rows(terminal: &TerminalView, state: &Actions) -> Vec<ShortcutRow> {
    shortcut_rows_in_context(terminal, state, false)
}

pub(crate) fn shortcut_rows_in_context(
    terminal: &TerminalView,
    state: &Actions,
    sidebar_forced: bool,
) -> Vec<ShortcutRow> {
    let context = actions::presentation::UiContext {
        focused: true,
        sidebar_forced,
    };
    let keys = actions::presentation::key_rows(terminal, state, context);
    // The Settings sheet shows the keys' state for the terminal it returns to.
    let mut rows = actions::presentation::command_rows(terminal, state, context)
        .into_iter()
        .map(|action| {
            let shortcut_eligible = keys
                .iter()
                .any(|key| key.info.command == action.info.command && key.available)
                // These keep their ⌘ keys in the prefix style.
                && ((action.info.command != Command::Palette
                    && Step::for_command(action.info.command).is_none())
                    || !actions::command_priority_masked(terminal, state));
            ShortcutRow {
                command_id: Some(action.info.name),
                shortcuts: actions::presentation::shortcut_labels(terminal, state, &action),
                label: action.label,
                available: action.available,
                reason: action.reason,
                shortcut_eligible,
            }
        })
        .collect::<Vec<_>>();
    rows.push(ShortcutRow {
        command_id: None,
        label: "Command Palette (alternate shortcut)".into(),
        shortcuts: vec![HELP_SHORTCUT.into()],
        available: actions::catalog_context_available(terminal)
            && !actions::command_priority_masked(terminal, state),
        reason: None,
        shortcut_eligible: actions::catalog_context_available(terminal)
            && !actions::command_priority_masked(terminal, state),
    });
    let available =
        actions::catalog_context_available(terminal) && !actions::key_path_masked(terminal, state);
    rows.push(ShortcutRow {
        command_id: None,
        label: "Go through the sidebar".into(),
        shortcuts: if state.herdr_prefix {
            state.host_shortcut_labels(terminal, Command::WorkspacePicker)
        } else {
            vec!["⇧⌘L".into()]
        },
        available,
        reason: None,
        shortcut_eligible: available,
    });
    // The clipboard keys reach the program then; the menus still copy and paste.
    let to_program = actions::command_priority_masked(terminal, state);
    rows.extend([
        ShortcutRow {
            command_id: None,
            label: "Settings".into(),
            shortcuts: vec![SETTINGS_SHORTCUT.into()],
            available: true,
            reason: None,
            shortcut_eligible: true,
        },
        ShortcutRow {
            command_id: None,
            label: "Copy".into(),
            shortcuts: vec!["⌘C".into()],
            available: !to_program,
            reason: to_program.then(|| SENT_TO_PROGRAM.to_owned()),
            shortcut_eligible: !to_program,
        },
        ShortcutRow {
            command_id: None,
            label: "Paste".into(),
            shortcuts: vec!["⌘V".into()],
            available: !to_program,
            reason: to_program.then(|| SENT_TO_PROGRAM.to_owned()),
            shortcut_eligible: !to_program,
        },
    ]);
    rows
}

impl ShortcutRow {
    pub(crate) fn display(&self, herdr_prefix: bool) -> String {
        let keys = if self.shortcuts.is_empty() {
            "—".into()
        } else {
            self.shortcuts.join(if herdr_prefix { " / " } else { ", " })
        };
        let availability = if self.available {
            String::new()
        } else if let Some(reason) = &self.reason {
            format!(" ({reason})")
        } else {
            " (unavailable)".into()
        };
        let key_policy = if !self.available && self.shortcut_eligible {
            " · shortcut available"
        } else {
            ""
        };
        format!("{} · {keys}{availability}{key_policy}", self.label)
    }
}

pub(crate) const fn terminal_priority(values: &Values) -> bool {
    values.terminal_priority
}

/// Edits the setting already read by `actions::shortcut`.
pub(crate) fn set_terminal_priority(values: &mut Values, enabled: bool) {
    values.terminal_priority = enabled;
}

#[cfg(test)]
#[path = "keyboard_tests.rs"]
mod tests;
