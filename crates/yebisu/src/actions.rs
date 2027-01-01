//! P7's single catalog view, shared by shortcuts, buttons and the palette.
//! Keyless native menus and Settings labels also derive from this catalog.
pub(crate) mod availability;
pub(crate) mod herdr_keys;
pub(crate) mod moves;
pub(crate) mod presentation;

use crate::{
    app::Smoke,
    board::{Navigation, Target, snapshot},
    core::{
        Command as CoreCommand, DocRows, SessionInfo, TabInfo,
        pane_tree::{Direction, Layout, layout, neighbour},
    },
    terminal_view::TerminalView,
};
use gpui::Keystroke;
use sheprd_commands::{Command, CommandInfo};
use std::collections::BTreeSet;

pub(crate) struct Actions {
    pub board_hidden: bool,
    pub palette: crate::palette::PaletteState,
    pub terminal_priority: bool,
    pub consumed: BTreeSet<String>,
    pub held_key: crate::terminal_controls::unfinished::HeldKey,
    /// When the app was away from the front last, its return included: every
    /// press from before is over.
    pub away_at: Option<std::time::Instant>,
    pub herdr_prefix: bool,
    pub use_server_keybindings: bool,
    pub host_keys: herdr_keys::HostKeys,
    pub key_style: herdr_keys::Style,
    /// Why the last key binding's command did not run. Kept apart from the
    /// live status, which each live update replaces (L57).
    pub key_status: Option<KeyStatus>,
    /// The publication (connection, epoch) drawn when a change of the
    /// Herdr 2 panes was sent (`moves.rs`).
    pub panes_changing: Option<(u64, u64)>,
}

/// A key binding's failure reason, for the terminal it happened on: another
/// host, a new connection or another board selection never shows it.
pub(crate) struct KeyStatus {
    pub text: String,
    host: String,
    generation: u64,
    selection: u64,
}

impl KeyStatus {
    pub(crate) fn new(text: String, terminal: &TerminalView, selection: u64) -> Self {
        Self {
            text,
            host: terminal.reconnect.target.clone(),
            generation: terminal.link.generation,
            selection,
        }
    }

    pub(crate) fn current(&self, terminal: &TerminalView, selection: u64) -> bool {
        self.host == terminal.reconnect.target
            && self.generation == terminal.link.generation
            && self.selection == selection
    }
}
impl Default for Actions {
    fn default() -> Self {
        Self {
            board_hidden: false,
            palette: crate::palette::PaletteState::default(),
            terminal_priority: false,
            consumed: BTreeSet::new(),
            held_key: crate::terminal_controls::unfinished::HeldKey::default(),
            away_at: None,
            herdr_prefix: false,
            use_server_keybindings: true,
            host_keys: herdr_keys::HostKeys::default(),
            key_style: herdr_keys::Style::default(),
            key_status: None,
            panes_changing: None,
        }
    }
}
impl Actions {
    pub(crate) fn host_shortcut_labels(
        &self,
        terminal: &TerminalView,
        command: Command,
    ) -> Vec<String> {
        if terminal.core_mode && command != Command::Keybinds && !core_recognizes(command) {
            return Vec::new();
        }
        self.host_keys
            .labels(terminal, self.use_server_keybindings, command)
    }

    /// The key to show beside `command`, or `None` when no key runs it: no
    /// Herdr binding, or a ⌘ key that terminal priority gives to the program.
    pub(crate) fn first_shortcut(
        &self,
        terminal: &TerminalView,
        command: Command,
        ipad: &'static str,
    ) -> Option<String> {
        if self.herdr_prefix {
            self.host_shortcut_labels(terminal, command)
                .into_iter()
                .next()
        } else {
            (!command_priority_masked(terminal, self)).then(|| ipad.into())
        }
    }
}

pub(crate) const SETTINGS_SHORTCUT: &str = "⌘,";
pub(crate) const HELP_SHORTCUT: &str = "⌘/";

pub(crate) struct Action {
    pub info: &'static CommandInfo,
    pub label: String,
    pub shortcuts: &'static [&'static str],
    pub available: bool,
    pub reason: Option<String>,
    pub unavailable_reason: Option<availability::UnavailableReason>,
}
pub(crate) fn supported(command: Command) -> bool {
    use Command::*;
    matches!(
        command,
        Find | CopyMode
            | Tab
            // New space (plan v2 7.6): a Herdr 1 workspace, from the footer.
            | Workspace
            // Of the open space (`shell/worktree.rs`).
            | NewWorktree
            | SplitRight
            | SplitDown
            | NextTab
            | PreviousTab
            | FocusLeft
            | FocusRight
            | FocusUp
            | FocusDown
            | NextPane
            | PreviousPane
            | Zoom
            | ClosePane
            // N panes: step resize and Resize mode (Herdr 2 locally,
            // Herdr 1 through the daemon's advertised `pane.resize`).
            | ResizeLeft
            | ResizeRight
            | ResizeUp
            | ResizeDown
            | ResizeMode
            | CloseTab
            | ReopenClosedTab
            | MoveTabPrevious
            | MoveTabNext
            // Through the tabs shown before (`shell/tab_history.rs`).
            | Back
            | Forward
            | TabNumber(1..=9)
            | ToggleSidebar
            | Palette
            // Issue #143: renamed in place in the native inline field.
            | RenamePane
            | RenameTab
            | RenameWorkspace
            // The app zoom (text_scale.rs).
            | IncreaseFontSize
            | DecreaseFontSize
            | ResetFontSize
    )
}
fn rename(command: Command) -> bool {
    matches!(
        command,
        Command::RenamePane | Command::RenameTab | Command::RenameWorkspace
    )
}
fn local(command: Command) -> bool {
    matches!(command, Command::ToggleSidebar | Command::Palette)
}
// Shared command context, independent of whether a command needs an RPC.
// Focus/scene and keyboard priority remain entry-point policy, not transport state.
pub(crate) fn catalog_context_available(terminal: &TerminalView) -> bool {
    terminal.open
        && (!terminal.core_mode || terminal.core.is_some())
        && terminal
            .live
            .surface
            .as_ref()
            .is_none_or(|s| s.popup.is_none())
        && terminal.input.composition.text.is_empty()
}
/// The commands that came after those a person learned first: they push none
/// of them from its place or its key.
pub(crate) fn came_later(command: Command) -> bool {
    use Command::*;
    matches!(
        command,
        Back | Forward | NewWorktree | ReopenClosedTab | CopyMode | MoveTabPrevious | MoveTabNext
    )
}
/// The keys of `info`. With Settings › Command key: Ctrl a program gets ⌘[ as
/// Escape, ⌘N as Control-N and so on: the commands added later take none of
/// the keys it had.
fn default_shortcuts(terminal: &TerminalView, info: &CommandInfo) -> &'static [&'static str] {
    let later = came_later(info.command) || info.command == Command::Find && terminal.core_mode;
    if later && later_keys_to_program(terminal) {
        return &[];
    }
    info.default_shortcuts()
}
pub(crate) fn catalog(terminal: &TerminalView) -> Vec<Action> {
    let core = current_core_session(terminal);
    sheprd_commands::COMMANDS
        .iter()
        .filter(|i| supported(i.command))
        .map(|info| {
            let label = crate::i18n::command(info);
            let outcome = availability::evaluate(terminal, info.command, core.as_ref());
            let available = outcome.is_ok();
            let unavailable_reason = outcome.err();
            let reason = unavailable_reason.as_ref().map(ToString::to_string);
            Action {
                info,
                label,
                shortcuts: default_shortcuts(terminal, info),
                available,
                reason,
                unavailable_reason,
            }
        })
        .collect()
}
/// Terminal priority over Command-held control: no iPad ⌘ shortcut or OS menu
/// row runs then (the keys belong to the terminal).
pub(crate) fn command_priority_masked(terminal: &TerminalView, state: &Actions) -> bool {
    state.terminal_priority && terminal.input.options.command_control
}

/// Command-held control: the ⌘ keys the app took on after people had set it
/// (⌘E, ⌘P, ⇧⌘M, ⌥⌘1 to 9, and those of `default_shortcuts`) stay the
/// program's Control chords, whatever the priority. Their functions are in the
/// menus, the palette and the sidebar. A ⌘ key added from now on belongs here
/// too.
pub(crate) fn later_keys_to_program(terminal: &TerminalView) -> bool {
    terminal.input.options.command_control
}

fn mask_catalog(terminal: &TerminalView, masked: bool) -> Vec<Action> {
    let mut rows = catalog(terminal);
    for row in &mut rows {
        if masked && row.available {
            row.available = false;
            row.reason = Some("Command unavailable in this context".into());
            row.unavailable_reason = Some(availability::UnavailableReason::Context);
        }
    }
    rows
}

/// The catalog with the entry-point policy applied: the same rows the OS menu
/// shows and the execution gate checks. Without terminal focus, or with
/// terminal priority over Command-held control, no catalog command runs, so
/// none is available.
pub(crate) fn catalog_effective(
    terminal: &TerminalView,
    state: &Actions,
    focused: bool,
) -> Vec<Action> {
    mask_catalog(
        terminal,
        !focused || command_priority_masked(terminal, state),
    )
}

/// Whether a displayed shortcut is masked by terminal priority. A Herdr prefix
/// chord holds no ⌘ and `run_shortcut` (terminal_controls.rs) never applies the
/// priority mask to it (L57), so with the prefix style on only focus masks it.
pub(crate) fn key_path_masked(terminal: &TerminalView, state: &Actions) -> bool {
    !state.herdr_prefix && command_priority_masked(terminal, state)
}

/// The catalog as the keys Settings displays can run it: the Herdr chords with
/// the prefix style, the iPad ⌘ shortcuts without it.
pub(crate) fn catalog_for_keys(
    terminal: &TerminalView,
    state: &Actions,
    focused: bool,
) -> Vec<Action> {
    mask_catalog(terminal, !focused || key_path_masked(terminal, state))
}
fn core_recognizes(command: Command) -> bool {
    use Command::*;
    matches!(
        command,
        Find | CopyMode
            | Tab
            | CloseTab
            | NewWorktree
            | ReopenClosedTab
            | MoveTabPrevious
            | MoveTabNext
            | Back
            | Forward
            | SplitRight
            | SplitDown
            | TabNumber(1..=9)
            | NextTab
            | PreviousTab
            | FocusLeft
            | FocusRight
            | FocusUp
            | FocusDown
            | NextPane
            | PreviousPane
            | Zoom
            | ClosePane
            | ResizeLeft
            | ResizeRight
            | ResizeUp
            | ResizeDown
            | ResizeMode
            | ToggleSidebar
            | Palette
    )
}

pub(crate) fn current_core_session(terminal: &TerminalView) -> Option<SessionInfo> {
    let core = terminal.core.as_ref()?;
    core.sessions(terminal.live.input_epoch)
        .into_iter()
        .find(|row| row.name == core.name())
}

fn core_action(
    command: Command,
    session: &SessionInfo,
) -> Result<CoreCommand, availability::UnavailableReason> {
    use Command::*;
    use availability::UnavailableReason as R;
    let selected = session.tabs.iter().position(|tab| tab.active);
    let current = selected.and_then(|index| session.tabs.get(index));
    let select = |index: usize| {
        session
            .tabs
            .get(index)
            .map(|tab| CoreCommand::SelectTab(tab.id.clone()))
            .ok_or(R::MissingTarget)
    };
    match command {
        // With nothing open and a shared layout that can be read, a new tab
        // is a new shared space, not a tab only the iPad has.
        Tab if session.tabs.is_empty()
            && session.doc.as_ref().is_some_and(
                |doc| matches!(&doc.state, DocRows::Readable(spaces) if spaces.is_empty()),
            ) =>
        {
            Ok(CoreCommand::NewDocSpace(0))
        }
        Tab => Ok(CoreCommand::NewTab),
        CloseTab => current
            .map(|tab| CoreCommand::CloseTab(tab.id.clone()))
            .ok_or(R::MissingTarget),
        // Any number of panes: the focused pane splits (N panes), unless the
        // tab's document layout is one the iPad cannot change.
        SplitRight | SplitDown => {
            let tab = current.ok_or(R::MissingTarget)?;
            if tab.protected {
                return Err(R::Unsupported);
            }
            Ok(CoreCommand::SplitInDirection(command == SplitDown))
        }
        TabNumber(number @ 1..=9) => select((number - 1) as usize).map_err(|_| R::MissingTab {
            number,
            count: session.tabs.len(),
        }),
        NextTab | PreviousTab => {
            if session.tabs.len() < 2 {
                return Err(R::NeedTwoTabs);
            }
            let selected = selected.ok_or(R::MissingTarget)?;
            let index = if command == NextTab {
                (selected + 1) % session.tabs.len()
            } else {
                (selected + session.tabs.len() - 1) % session.tabs.len()
            };
            select(index)
        }
        MoveTabPrevious | MoveTabNext => {
            if session.tabs.len() < 2 {
                return Err(R::NeedTwoTabs);
            }
            let tab = current.ok_or(R::MissingTarget)?;
            Ok(CoreCommand::MoveTab(tab.id.clone(), command == MoveTabNext))
        }
        ReopenClosedTab => Ok(CoreCommand::Reopen),
        NextPane | PreviousPane | FocusLeft | FocusRight | FocusUp | FocusDown => {
            focus_action(command, current.ok_or(R::MissingTarget)?)
        }
        Zoom => {
            let tab = current.ok_or(R::MissingTarget)?;
            if tab.panes.len() < 2 {
                return Err(R::NeedTwoPanes);
            }
            Ok(CoreCommand::ToggleZoom)
        }
        // Confirmed first (`pane_controls.rs`); the last pane is Close Tab.
        ClosePane => {
            let tab = current.ok_or(R::MissingTarget)?;
            if tab.protected {
                return Err(R::Unsupported);
            }
            let pane = tab.panes.get(tab.focused_pane).ok_or(R::MissingTarget)?;
            Ok(CoreCommand::ClosePane(pane.clone()))
        }
        ResizeLeft | ResizeRight | ResizeUp | ResizeDown => {
            let tab = current.ok_or(R::MissingTarget)?;
            if tab.panes.len() < 2 {
                return Err(R::NeedTwoPanes);
            }
            if tab.protected || tab.zoomed {
                return Err(R::Unsupported);
            }
            let direction = direction(command).ok_or(R::Unsupported)?;
            if !resizable(tab, direction) {
                return Err(R::WrongOrientation);
            }
            Ok(CoreCommand::ResizePane(direction))
        }
        _ => Err(R::Unsupported),
    }
}

/// The screen direction of a focus or resize command.
fn direction(command: Command) -> Option<Direction> {
    use Command::*;
    Some(match command {
        FocusLeft | ResizeLeft => Direction::Left,
        FocusRight | ResizeRight => Direction::Right,
        FocusUp | ResizeUp => Direction::Up,
        FocusDown | ResizeDown => Direction::Down,
        _ => return None,
    })
}

/// The tab laid out on a fixed canvas: the arrangement focus and resize
/// availability are judged on, whatever the column's size (N panes).
fn virtual_layout(tab: &TabInfo) -> Option<(crate::core::pane_tree::Node, Layout)> {
    let tree = tab.layout()?;
    let laid = layout(&tree, 4096, 4096, None);
    laid.fits.then_some((tree, laid))
}

/// Whether the focused pane has a line to move along `direction`'s axis.
fn resizable(tab: &TabInfo, direction: Direction) -> bool {
    virtual_layout(tab).is_some_and(|(tree, laid)| {
        crate::core::pane_tree::step(&tree, &laid, tab.focused_pane, direction, 1, 1).is_some()
    })
}

/// Resize mode needs a line to drag: two panes or more the iPad may change.
pub(crate) fn resize_mode_check(
    session: &SessionInfo,
) -> Result<(), availability::UnavailableReason> {
    use availability::UnavailableReason as R;
    let tab = session
        .tabs
        .iter()
        .find(|tab| tab.active)
        .ok_or(R::MissingTarget)?;
    if tab.panes.len() < 2 {
        return Err(R::NeedTwoPanes);
    }
    if tab.protected || tab.zoomed {
        return Err(R::Unsupported);
    }
    Ok(())
}

/// Resize mode needs a line to drag: two panes or more the iPad may change.
#[cfg(test)]
pub(crate) fn resize_mode_available(session: &SessionInfo) -> bool {
    resize_mode_check(session).is_ok()
}

/// Next/Previous visit every pane in tree order and wrap; arrows go to the
/// nearest pane on that side (`pane_tree::neighbour`), none at the edge.
fn focus_action(
    command: Command,
    tab: &TabInfo,
) -> Result<CoreCommand, availability::UnavailableReason> {
    use availability::UnavailableReason as R;
    let count = tab.panes.len();
    if count < 2 {
        return Err(R::NeedTwoPanes);
    }
    let focused = tab.focused_pane.min(count - 1);
    let next = match command {
        Command::NextPane => (focused + 1) % count,
        Command::PreviousPane => (focused + count - 1) % count,
        _ => {
            let direction = direction(command).ok_or(R::WrongOrientation)?;
            let Some((_, laid)) = virtual_layout(tab) else {
                return Err(R::WrongOrientation);
            };
            neighbour(&laid.rects, focused, direction).ok_or(R::WrongOrientation)?
        }
    };
    if next == tab.focused_pane {
        return Err(R::AlreadyFocused);
    }
    Ok(CoreCommand::FocusAddress(tab.panes[next].clone()))
}

#[cfg(test)]
pub(crate) fn shortcut(
    terminal: &TerminalView,
    actions: &Actions,
    key: &Keystroke,
) -> Option<Command> {
    shortcut_candidate(terminal, actions, key).filter(|command| {
        catalog(terminal)
            .iter()
            .any(|a| a.info.command == *command && a.available)
    })
}
// Recognition precedes availability: stale native commands must not fall through
// into terminal input when their capability disappears. Policy exclusions still
// belong to the terminal/IME, as before.
pub(crate) fn shortcut_candidate(
    terminal: &TerminalView,
    actions: &Actions,
    key: &Keystroke,
) -> Option<Command> {
    if !catalog_context_available(terminal)
        || (actions.terminal_priority && terminal.input.options.command_control)
    {
        return None;
    }
    if Keystroke::parse("cmd-/")
        .is_ok_and(|help| help.key == key.key && help.modifiers == key.modifiers)
    {
        return Some(Command::Keybinds);
    }
    catalog(terminal)
        .into_iter()
        .filter(|action| !terminal.core_mode || core_recognizes(action.info.command))
        .find(|a| {
            a.shortcuts.iter().any(|s| {
                Keystroke::parse(s).is_ok_and(|mut binding| {
                    normalize_shortcut(&mut binding);
                    binding.key == key.key && binding.modifiers == key.modifiers
                })
            })
        })
        .map(|a| a.info.command)
}
// UIKit names shifted symbols by their resulting US-layout character and
// clears Shift before dispatch (herdr-uikit a573fb3, keymap.rs). Letters and named
// keys retain Shift. Normalize catalog bindings, never incoming text events.
fn normalize_shortcut(binding: &mut Keystroke) {
    if !binding.modifiers.shift {
        return;
    }
    let shifted = match binding.key.as_str() {
        "[" => "{",
        "]" => "}",
        // These are the only shifted-symbol defaults in the supported catalog.
        _ => return,
    };
    binding.key = shifted.into();
    binding.modifiers.shift = false;
}
impl Smoke {
    /// The current Herdr 2 tabs and their stable IDs for the shared tab strip.
    pub(crate) fn core_tabs(&self) -> Vec<TabInfo> {
        current_core_session(&self.terminal).map_or_else(Vec::new, |session| session.tabs)
    }

    /// Focus or close the tab the user actually saw. C2 retains the selected
    /// host and generation from when it rendered the tab.
    pub(crate) fn core_tab_action(
        &mut self,
        host: &str,
        generation: u64,
        id: &str,
        close: bool,
    ) -> crate::Result<()> {
        if host != self.terminal.reconnect.target
            || generation != self.terminal.link.generation
            || !self.terminal.live.connected
            || !self.core_tabs().iter().any(|tab| tab.id == id)
        {
            return Err(crate::Error::Ssh("Stale Herdr 2 tab; tap again".into()));
        }
        self.try_core_command(if close {
            CoreCommand::CloseTab(id.to_owned())
        } else {
            CoreCommand::SelectTab(id.to_owned())
        })
    }

    pub(crate) fn run_action(&mut self, command: Command) -> crate::Result<()> {
        self.input_transition(|this| this.run_action_inner(command))
    }
    fn run_action_inner(&mut self, command: Command) -> crate::Result<()> {
        // A new action replaces an earlier key binding's failure.
        self.actions.key_status = None;
        // A sheet over the terminal (Settings or Hosts, A6) blocks actions.
        if self.input_modal() || self.new_space_open() {
            return Err(crate::Error::Settings(
                "terminal action blocked by settings".into(),
            ));
        }
        if matches!(command, Command::CloseTab | Command::ClosePane) {
            self.note_close();
        }
        // Copy mode types nothing, so a message on its way goes on.
        if command != Command::CopyMode {
            self.handoff.cancel();
        }
        self.handoff.selection = None;
        if let Some(step) = moves::step(command)
            && moves::follows_pane_change(&self.terminal, &self.actions, command)
        {
            return self.try_core_command(CoreCommand::FocusPane(step));
        }
        if !catalog(&self.terminal)
            .iter()
            .any(|a| a.info.command == command && a.available)
        {
            return Err(crate::Error::Ssh("Action unavailable".into()));
        }
        match command {
            Command::ToggleSidebar if self.toggle_compact_sidebar() => return Ok(()),
            Command::ToggleSidebar => {
                // Command-B and the palette row would change nothing while
                // the width forces the rail: say why (L4 review F1).
                if let Some(reason) = crate::shell::rail::toggle_unavailable(&self.chrome_state()) {
                    return Err(crate::Error::Settings(reason.into()));
                }
                self.toggle_sidebar();
                return Ok(());
            }
            Command::Palette => {
                return Err(crate::Error::PaletteUiContext);
            }
            command if rename(command) => return self.run_rename_command(command),
            // `run_command` runs these.
            Command::IncreaseFontSize
            | Command::DecreaseFontSize
            | Command::ResetFontSize
            | Command::NewWorktree
            | Command::Back
            | Command::Forward => {
                return Err(crate::Error::PaletteUiContext);
            }
            // Asks first (`close_ask.rs`); the answer sends it.
            Command::CloseTab | Command::ClosePane => {
                if let Some(asked) = self.ask_close_command(command) {
                    return asked;
                }
            }
            Command::CopyMode => {
                self.start_copy_mode();
                return Ok(());
            }
            Command::ResizeMode if self.terminal.core_mode => {
                self.toggle_resize_mode();
                return Ok(());
            }
            _ => {}
        }
        if self.terminal.core_mode {
            let session = current_core_session(&self.terminal)
                .ok_or_else(|| crate::Error::Ssh("Waiting for Herdr 2 session".into()))?;
            let action = core_action(command, &session)
                .map_err(|reason| crate::Error::Ssh(reason.to_string()))?;
            match action {
                CoreCommand::SelectTab(id) | CoreCommand::CloseTab(id) => {
                    let close = command == Command::CloseTab;
                    let host = self.terminal.reconnect.target.clone();
                    self.core_tab_action(&host, self.terminal.link.generation, &id, close)?;
                }
                // Close Pane asks first; the confirmation sends it.
                CoreCommand::ClosePane(pane) => self.ask_close_pane(pane),
                _ => {
                    let step = moves::step(command).map(CoreCommand::FocusPane);
                    self.try_core_command(step.unwrap_or(action))?;
                }
            }
            return Ok(());
        }
        let terminal = &mut self.terminal;
        let mut live = terminal
            .link
            .inbox
            .try_lock()
            .map_err(|_| crate::Error::Ssh("Host state busy; try again".into()))?;
        if !live.connected
            || live.version_mismatch.get().is_some()
            || terminal.navigating.is_some()
            || live.surface.as_ref().is_some_and(|s| s.popup.is_some())
        {
            return Err(crate::Error::Ssh(
                "Host unavailable or command pending".into(),
            ));
        }
        let current =
            snapshot(&live).ok_or_else(|| crate::Error::Ssh("Waiting for snapshot".into()))?;
        let shown = snapshot(&terminal.live)
            .ok_or_else(|| crate::Error::Ssh("Waiting for display".into()))?;
        if current.boot_id != shown.boot_id
            || current.focused_workspace_id != shown.focused_workspace_id
            || current.focused_tab_id != shown.focused_tab_id
            || current.focused_pane_id != shown.focused_pane_id
        {
            return Err(crate::Error::Ssh("Focus changed; try again".into()));
        }
        let (method, params) = availability::request(command, current)
            .ok_or_else(|| crate::Error::Ssh("Target unavailable".into()))?;
        if !live
            .methods
            .iter()
            .any(|available| available == method.as_str())
        {
            return Err(crate::Error::NativeMenu("capability changed"));
        }
        if !live
            .methods
            .iter()
            .any(|candidate| candidate == method.as_str())
        {
            return Err(crate::Error::NativeMenu("capability changed"));
        }
        let handle = terminal
            .link
            .handle
            .as_ref()
            .ok_or_else(|| crate::Error::Ssh("Disconnected".into()))?;
        let request = handle
            .request(&current.boot_id, method, params)
            .map_err(|e| crate::Error::Ssh(e.to_string()))?;
        terminal.navigating = Some(Navigation {
            boot: current.boot_id.clone(),
            revision: current.revision,
            target: Target::Command,
            request: request.clone(),
        });
        terminal.input.detach();
        live.pending_request = Some(request);
        live.completed_request = None;
        live.failed_request = None;
        self.observation
            .record(serde_json::json!({"kind":"action", "method":method.as_str()}));
        Ok(())
    }
}

#[cfg(test)]
#[path = "action_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "actions/availability_tests.rs"]
mod availability_tests;

#[cfg(test)]
#[path = "action_panes_tests.rs"]
mod panes_tests;
