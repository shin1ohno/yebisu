//! The keys of Next Agent and Previous Agent
//! (`shell/sidebar/steps.rs` runs them).
use sheprd_commands::Command;

pub(crate) fn is_agent_command(command: Command) -> bool {
    matches!(command, Command::NextAgent | Command::PreviousAgent)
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
