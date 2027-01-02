use super::{catalog_context_available, core_action, local, rename};
use crate::{board::snapshot, core::SessionInfo, terminal_view::TerminalView, text_scale::Step};
use serde_json::Value;
use sheprd_client::{Method, protocol::ClientShellSnapshot};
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
    MissingTab { number: u8, count: usize },
    NeedTwoTabs,
    NeedTwoPanes,
    NoOtherTab,
    NothingClosed,
    WrongOrientation,
    OnePaneShown,
    AlreadyFocused,
    ForcedSidebar,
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
            Self::NoOtherTab => "No other tab was shown",
            Self::NothingClosed => "Nothing was closed here",
            Self::NeedTwoPanes => "At least two panes are required",
            Self::WrongOrientation => "No pane in that direction",
            Self::OnePaneShown => crate::core::ONE_SHOWN,
            Self::AlreadyFocused => "That pane is already focused",
            Self::ForcedSidebar => crate::shell::rail::WINDOW_TOO_NARROW,
            Self::Rename(reason) => reason,
        })
    }
}

/// The Herdr 1 request a command becomes against `shown`. With no space
/// open there is none to put a tab in: New tab then starts a space.
pub(super) fn request(command: Command, shown: &ClientShellSnapshot) -> Option<(Method, Value)> {
    if command == Command::Tab && shown.workspaces.is_empty() {
        return Some((Method::WorkspaceCreate, serde_json::json!({"focus": true})));
    }
    sheprd_commands::request(command, shown)
}

fn resizes(command: Command) -> bool {
    use Command::*;
    matches!(
        command,
        ResizeLeft | ResizeRight | ResizeUp | ResizeDown | ResizeMode
    )
}

/// Whether the column draws one pane alone now, for want of room or Zoom.
pub(crate) fn one_pane_shown(terminal: &TerminalView) -> bool {
    let surface = terminal.live.surface.as_ref();
    surface.is_some_and(|surface| surface.panes.len() == 1)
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
    if terminal.core_mode && core.is_none() {
        return Err(R::CoreSession);
    }
    if local(command) {
        return Ok(());
    }
    // On any host, also while this one is not connected.
    let [back, forward] = terminal.visits;
    match command {
        Command::Back if !back => return Err(R::NoOtherTab),
        Command::Forward if !forward => return Err(R::NoOtherTab),
        Command::Back | Command::Forward => return Ok(()),
        Command::ReopenClosedTab if !terminal.core_mode => return Err(R::Unsupported),
        _ => {}
    }
    if terminal.core_mode && command == Command::Workspace {
        return Err(R::Unsupported);
    }
    if !terminal.core_mode && command == Command::ResizeMode {
        return Err(R::Unsupported);
    }
    if terminal.core_mode && rename(command) {
        if terminal.live.version_mismatch.get().is_some() {
            return Err(R::Version);
        }
        return crate::shell::rename::herdr2::command_unavailable(terminal, command)
            .map_or(Ok(()), |reason| Err(R::Rename(reason)));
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
            Command::RenamePane => (Method::PaneRename, shown.focused_pane_id.is_some()),
            Command::RenameTab => (Method::TabRename, shown.focused_tab_id.is_some()),
            Command::RenameWorkspace => (
                Method::WorkspaceRename,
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
    if command == Command::NewWorktree {
        return crate::shell::worktree::origin(terminal, None).map(|_| ());
    }
    if command == Command::CopyMode {
        let shown = terminal.live.surface.is_some();
        return shown.then_some(()).ok_or(R::MissingTarget);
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
        if command == Command::ReopenClosedTab
            && !crate::core::closed::any(&terminal.reconnect.target, &session.name)
        {
            return Err(R::NothingClosed);
        }
        if command == Command::ResizeMode {
            super::resize_mode_check(session)?;
        } else {
            core_action(command, session)?;
        }
        // The tab has a line to move, but no room to show it (#1593).
        return if resizes(command) && one_pane_shown(terminal) {
            Err(R::OnePaneShown)
        } else {
            Ok(())
        };
    }
    if terminal.navigating.is_some() {
        return Err(R::Pending);
    }
    let shown = snapshot(&terminal.live).ok_or(R::MissingSnapshot)?;
    let request = request(command, shown);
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
    if request.is_none()
        && shown.focused_tab_id.is_some()
        && matches!(command, Command::MoveTabPrevious | Command::MoveTabNext)
    {
        return Err(R::NeedTwoTabs);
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
