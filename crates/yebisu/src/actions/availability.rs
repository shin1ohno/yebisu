use super::{catalog_context_available, core_action, local, rename};
use crate::{board::snapshot, core::SessionInfo, terminal_view::TerminalView, text_scale::Step};
use sheprd_commands::Command;
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum UnavailableReason {
    Context,
    Unsupported,
    Disconnected,
    Suspended,
    Version,
    Pending,
    MissingSnapshot,
    MissingTarget,
    MissingMethod,
    CoreSession,
    MissingTab {
        number: u8,
        count: usize,
    },
    NeedTwoTabs,
    NeedTwoPanes,
    WrongOrientation,
    AlreadyFocused,
    ForcedSidebar,
    TerminalPriority,
    Zoomed,
    /// The tab's document layout is one the iPad cannot change.
    ProtectedLayout,
    Rename(&'static str),
}

impl fmt::Display for UnavailableReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Self::MissingTab { number, count } = self {
            return write!(f, "Tab {number} is missing; {count} tabs here");
        }
        f.write_str(match self {
            Self::Context => "Terminal context unavailable",
            Self::Unsupported => "Command unavailable on this host",
            Self::Disconnected => "Host disconnected",
            Self::Suspended => "Host suspended",
            Self::Version => "Host version mismatch",
            Self::Pending => "Navigation pending",
            Self::MissingSnapshot => "Waiting for host state",
            Self::MissingTarget => "Target unavailable",
            Self::MissingMethod => "Host does not advertise this command",
            Self::CoreSession => "Waiting for Herdr 2 session",
            Self::MissingTab { .. } => return Err(fmt::Error),
            Self::NeedTwoTabs => "At least two tabs are required",
            Self::NeedTwoPanes => "At least two panes are required",
            Self::WrongOrientation => "No pane in that direction",
            Self::AlreadyFocused => "That pane is already focused",
            Self::ForcedSidebar => crate::shell::rail::WINDOW_TOO_NARROW,
            Self::TerminalPriority => "Shortcut priority is Terminal",
            Self::Zoomed => "Unzoom the pane first",
            Self::ProtectedLayout => crate::core::PROTECTED_LAYOUT,
            Self::Rename(reason) => reason,
        })
    }
}

pub(super) fn evaluate(
    terminal: &TerminalView,
    command: Command,
    core: Option<&SessionInfo>,
) -> Result<(), UnavailableReason> {
    use UnavailableReason as R;
    // The app zoom needs no terminal.
    if Step::for_command(command).is_some() {
        return Ok(());
    }
    if !catalog_context_available(terminal) {
        return Err(R::Context);
    }
    // Before the host's state: a redial has no session to show yet.
    if local(command) {
        return Ok(());
    }
    if terminal.core_mode && matches!(command, Command::Find | Command::Workspace) {
        return Err(R::Unsupported);
    }
    if !terminal.core_mode && command == Command::ResizeMode {
        return Err(R::Unsupported);
    }
    if terminal.core_mode && rename(command) {
        if terminal.live.version_mismatch.get().is_some() {
            return Err(R::Version);
        }
        if core.is_none() && terminal.live.connected {
            return Err(R::CoreSession);
        }
        return crate::shell::rename::herdr2::command_unavailable(terminal, command)
            .map_or(Ok(()), |reason| Err(R::Rename(reason)));
    }
    // A failed dial publishes no session either, but none is awaited.
    let awaited = terminal.core.as_ref().is_some_and(|core| !core.finished());
    if terminal.core_mode && core.is_none() && awaited {
        return Err(R::CoreSession);
    }
    if !terminal.live.connected {
        return Err(R::Disconnected);
    }
    if terminal.reconnect.suspended {
        return Err(R::Suspended);
    }
    if terminal.live.version_mismatch.get().is_some() && (!terminal.core_mode || rename(command)) {
        return Err(R::Version);
    }
    if rename(command) {
        let shown = snapshot(&terminal.live).ok_or(R::MissingSnapshot)?;
        let (method, target) = match command {
            Command::RenamePane => (
                sheprd_client::Method::PaneRename,
                shown.focused_pane_id.is_some(),
            ),
            Command::RenameTab => (
                sheprd_client::Method::TabRename,
                shown.focused_tab_id.is_some(),
            ),
            Command::RenameWorkspace => (
                sheprd_client::Method::WorkspaceRename,
                shown.focused_workspace_id.is_some(),
            ),
            _ => return Err(R::Unsupported),
        };
        if !target {
            return Err(R::MissingTarget);
        }
        return if method.advertised_in(&terminal.live.methods) {
            Ok(())
        } else {
            Err(R::MissingMethod)
        };
    }
    if command == Command::Find {
        return if crate::find_view::available(terminal) {
            Ok(())
        } else {
            Err(R::MissingTarget)
        };
    }
    if terminal.core_mode {
        let session = core.ok_or(R::CoreSession)?;
        if command == Command::ResizeMode {
            return super::resize_mode_check(session);
        }
        return core_action(command, session).map(|_| ());
    }
    if terminal.navigating.is_some() {
        return Err(R::Pending);
    }
    let shown = snapshot(&terminal.live).ok_or(R::MissingSnapshot)?;
    let request = sheprd_commands::request(command, shown);
    if request.is_none()
        && let Command::TabNumber(number @ 1..=9) = command
    {
        let workspace = shown
            .workspaces
            .iter()
            .find(|item| Some(&item.workspace_id) == shown.focused_workspace_id.as_ref())
            .ok_or(R::MissingTarget)?;
        let count = shown
            .tabs
            .iter()
            .filter(|tab| tab.workspace_id == workspace.workspace_id)
            .count();
        if usize::from(number) > count {
            return Err(R::MissingTab { number, count });
        }
    }
    let (method, _) = request.ok_or(R::MissingTarget)?;
    if terminal
        .live
        .methods
        .iter()
        .any(|candidate| candidate == method.as_str())
    {
        Ok(())
    } else {
        Err(R::MissingMethod)
    }
}
