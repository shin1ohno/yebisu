//! The keys of Next Agent and Previous Agent
//! (`shell/sidebar/steps.rs` runs them).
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

/// yebisu's own keys: the shared catalog has none for these. The brackets
/// are the official app's.
pub(crate) fn shortcuts(command: Command) -> &'static [&'static str] {
    match command {
        Command::NextAgent => &["cmd-]"],
        Command::PreviousAgent => &["cmd-["],
        _ => &[],
    }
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
