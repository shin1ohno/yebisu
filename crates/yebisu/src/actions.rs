//! P7's single catalog view, shared by shortcuts, buttons and the palette.
//! Keyless native menus and Settings labels also derive from this catalog.
pub(crate) mod availability;
pub(crate) mod herdr_keys;
pub(crate) mod presentation;

use crate::{
    app::Smoke,
    board::{Navigation, Target, snapshot},
    core::{
        Command as CoreCommand, SessionInfo, TabInfo,
        pane_tree::{Direction, Layout, layout, neighbour},
    },
    terminal_input::Destination,
    terminal_view::TerminalView,
};
use gpui::Keystroke;
use sheprd_commands::{Command, CommandInfo};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) struct Actions {
    pub board_hidden: bool,
    pub palette: crate::palette::PaletteState,
    pub terminal_priority: bool,
    pub consumed: BTreeSet<String>,
    /// The pane each key that is down was pressed in, by its GPUI name;
    /// `None` when no pane took it (held_press.rs).
    pub pressed: BTreeMap<String, Option<Destination>>,
    pub herdr_prefix: bool,
    pub use_server_keybindings: bool,
    pub host_keys: herdr_keys::HostKeys,
    /// Why the last key binding's command did not run. Kept apart from the
    /// live status, which each live update replaces (L57).
    pub key_status: Option<KeyStatus>,
}

/// A key binding's failure reason, for the terminal it happened on: another
/// host, a new connection or another board selection never shows it.
pub(crate) struct KeyStatus {
    pub text: String,
    host: String,
    /// `None` once the text outlives its connection.
    generation: Option<u64>,
    selection: u64,
}

impl KeyStatus {
    pub(crate) fn new(text: String, terminal: &TerminalView, selection: u64) -> Self {
        Self {
            text,
            host: terminal.reconnect.target.clone(),
            generation: Some(terminal.link.generation),
            selection,
        }
    }

    /// The app is leaving the front, where the text cannot be read, and may
    /// end the connection meanwhile: the text waits for the return, also on a
    /// connection dialed again. Until one is up, the line says why not.
    pub(crate) fn outlive_connection(&mut self) {
        self.generation = None;
    }

    pub(crate) fn current(&self, terminal: &TerminalView, selection: u64) -> bool {
        self.host == terminal.reconnect.target
            && self
                .generation
                .map_or(terminal.live.connected, |generation| {
                    generation == terminal.link.generation
                })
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
            pressed: BTreeMap::new(),
            herdr_prefix: false,
            use_server_keybindings: true,
            host_keys: herdr_keys::HostKeys::default(),
            key_status: None,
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
            Some(ipad.into())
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
        Find | Tab
            // New space (plan v2 7.6): a Herdr 1 workspace, from the footer.
            | Workspace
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
                shortcuts: shortcuts(terminal, info),
                available,
                reason,
                unavailable_reason,
            }
        })
        .collect()
}
#[cfg(not(test))]
fn shortcuts(_: &TerminalView, info: &CommandInfo) -> &'static [&'static str] {
    info.default_shortcuts()
}
/// The keys follow the system of the build, so a test on Linux has to ask for
/// the iPad's.
#[cfg(test)]
fn shortcuts(terminal: &TerminalView, info: &CommandInfo) -> &'static [&'static str] {
    if terminal.ipad_keys {
        info.base_shortcuts()
    } else {
        info.default_shortcuts()
    }
}
/// Terminal priority over Command-held control: no iPad ⌘ shortcut or OS menu
/// row runs then (the keys belong to the terminal).
pub(crate) fn command_priority_masked(terminal: &TerminalView, state: &Actions) -> bool {
    state.terminal_priority && terminal.input.options.command_control
}

/// The rows terminal priority takes. Without the terminal's focus nothing runs
/// either; `presentation::apply_context` then names the focus instead.
fn mask_catalog(terminal: &TerminalView, masked: bool) -> Vec<Action> {
    let reason = availability::UnavailableReason::TerminalPriority;
    let mut rows = catalog(terminal);
    for row in &mut rows {
        if masked && row.available {
            row.available = false;
            row.reason = Some(reason.to_string());
            row.unavailable_reason = Some(reason.clone());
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
        Tab | CloseTab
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
        Tab => Ok(CoreCommand::NewTab),
        CloseTab => current
            .map(|tab| CoreCommand::CloseTab(tab.id.clone()))
            .ok_or(R::MissingTarget),
        // Any number of panes: the focused pane splits (N panes), unless the
        // tab's document layout is one the iPad cannot change.
        SplitRight | SplitDown => {
            let tab = current.ok_or(R::MissingTarget)?;
            if tab.protected {
                return Err(R::ProtectedLayout);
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
                return Err(R::ProtectedLayout);
            }
            let pane = tab.panes.get(tab.focused_pane).ok_or(R::MissingTarget)?;
            Ok(CoreCommand::ClosePane(pane.clone()))
        }
        ResizeLeft | ResizeRight | ResizeUp | ResizeDown => {
            let tab = current.ok_or(R::MissingTarget)?;
            resizable_tab(tab)?;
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
    resizable_tab(tab)
}

/// Whether the tab's lines can move at all.
fn resizable_tab(tab: &TabInfo) -> Result<(), availability::UnavailableReason> {
    use availability::UnavailableReason as R;
    if tab.panes.len() < 2 {
        return Err(R::NeedTwoPanes);
    }
    if tab.protected {
        return Err(R::ProtectedLayout);
    }
    if tab.zoomed {
        return Err(R::Zoomed);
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
        self.handoff.cancel();
        self.handoff.selection = None;
        if !catalog(&self.terminal)
            .iter()
            .any(|a| a.info.command == command && a.available)
        {
            return Err(crate::Error::Ssh("Action unavailable".into()));
        }
        match command {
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
            Command::IncreaseFontSize | Command::DecreaseFontSize | Command::ResetFontSize => {
                return Err(crate::Error::PaletteUiContext);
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
                _ => self.try_core_command(action)?,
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
        let (method, params) = sheprd_commands::request(command, current)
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
        let target = Target::of_command(method, &params, current, live.surface.as_deref());
        let request = handle
            .request(&current.boot_id, method, params)
            .map_err(|e| crate::Error::Ssh(e.to_string()))?;
        terminal.navigating = Some(Navigation {
            boot: current.boot_id.clone(),
            revision: current.revision,
            target,
            request,
        });
        terminal.input.detach();
        live.begin_navigation(terminal.navigating.clone());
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
pub(crate) mod availability_tests;

#[cfg(test)]
#[path = "action_panes_tests.rs"]
mod panes_tests;
