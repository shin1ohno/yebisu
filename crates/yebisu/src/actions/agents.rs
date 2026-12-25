//! Next Agent and Previous Agent (`shell/sidebar/steps.rs` runs them), and
//! the key of the sidebar's keyboard mode. The two steps have no key of
//! yebisu's own: Cmd-[ and Cmd-] are Back and Forward in the shared catalog.
use gpui::Keystroke;
use sheprd_commands::Command;

pub(crate) fn is_agent_command(command: Command) -> bool {
    matches!(
        command,
        Command::NextAgent
            | Command::PreviousAgent
            // The keyboard goes through the sidebar (`sidebar/cursor.rs`).
            | Command::WorkspacePicker
    )
}

/// The key that starts and ends going through the sidebar. ⌘P is search's
/// (`search/keys.rs`).
pub(crate) fn is_sidebar_key(key: &Keystroke) -> bool {
    let held = key.modifiers;
    key.key == "l" && held.platform && held.shift && held.number_of_modifiers() == 2
}

/// Shift-Command-L. The palette is a list of its own, so the catalog does not
/// have it.
pub(super) fn unlisted(key: &Keystroke) -> Option<Command> {
    is_sidebar_key(key).then_some(Command::WorkspacePicker)
}
