//! Keyless UIKit commands: labels advertise shortcuts without registering keys.
//! Native stale tags are discarded by the pinned SDK before action dispatch.
use crate::{
    actions,
    app::Smoke,
    board::snapshot,
    shell::{
        ChromeState, HerdrKind, compose_sheet,
        edit_bar::COPY_ONE_LINE_LABEL,
        host_menus::{self, MenuItemId, MenuScope},
        sidebar::AgentIdentity,
    },
    terminal_view::TerminalView,
};
use gpui::{Context, Menu, MenuItem, Window};
use sheprd_commands::Command;

const COPY_ONE_LINE: &str = "copy-as-one-line";
const COMPOSE: &str = "compose";
const PIN_AGENT: &str = "pin-agent";
const UNPIN_AGENT: &str = "unpin-agent";

#[derive(Clone, Debug, PartialEq, Eq)]
struct Scope {
    host: String,
    generation: u64,
    boot: String,
    workspace: Option<String>,
    tab: Option<String>,
    pane: Option<String>,
    epoch: u64,
    methods: Vec<String>,
    palette: bool,
    focused: bool,
    sidebar_forced: bool,
    availability: Vec<bool>,
}
impl Scope {
    fn current(
        terminal: &TerminalView,
        actions: &actions::Actions,
        focused: bool,
        sidebar_forced: bool,
    ) -> Self {
        let s = snapshot(&terminal.live);
        Self {
            host: terminal.reconnect.target.clone(),
            generation: terminal.link.generation,
            boot: s.map(|s| s.boot_id.clone()).unwrap_or_default(),
            workspace: s.and_then(|s| s.focused_workspace_id.clone()),
            tab: s.and_then(|s| s.focused_tab_id.clone()),
            pane: s.and_then(|s| s.focused_pane_id.clone()),
            epoch: terminal.live.input_epoch,
            methods: terminal.live.methods.clone(),
            palette: actions.palette.is_open(),
            focused,
            sidebar_forced,
            availability: catalog_rows_in_context(terminal, actions, focused, sidebar_forced)
                .iter()
                .map(|row| row.available)
                .collect(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, gpui::Action)]
#[action(namespace = yebisu, no_json)]
pub(crate) struct NativeCommand {
    name: String,
}
impl NativeCommand {
    /// The menu item a `NativeCommand` stands for, by catalog or item name.
    /// Tests only: the app builds its commands in `install_native_menus`.
    #[cfg(test)]
    pub(crate) fn named(name: impl Into<String>) -> Self {
        Self { name: name.into() }
    }
}

/// Shared Settings/menu presentation API. No platform keymap is modified.
/// Search opens from its shortcut and the palette; the keyless OS menu keeps
/// its pre-search command set. Rename Space is the Space menu's item. The app
/// zoom has its keys, the palette and the Display page.
pub(crate) fn in_os_menu(row: &actions::Action) -> bool {
    row.info.command != Command::Find
        && row.info.command != Command::RenameWorkspace
        && crate::text_scale::Step::for_command(row.info.command).is_none()
}

/// The menu items' subtitles: on Herdr 2 the disabled Rename items say why
/// (issue #143 decision 10), with `reason` for each item's name (#144 D3:
/// Rename Pane is never available, Rename Tab and Rename Space without the
/// document's); none on Herdr 1 (`reason` is `None`).
pub(crate) fn rename_subtitles(
    rows: &[MenuRow],
    host_menus: &[(&'static str, Vec<MenuRow>)],
    reason: Option<&dyn Fn(&str) -> &'static str>,
) -> Vec<(String, String)> {
    let Some(reason) = reason else {
        return Vec::new();
    };
    let renames = [
        "rename_tab",
        "rename_pane",
        host_menus::SpaceMenuItem::Rename.name(),
    ];
    rows.iter()
        .chain(host_menus.iter().flat_map(|(_, rows)| rows))
        .filter(|(name, _, enabled)| !enabled && renames.contains(&name.as_str()))
        .map(|(name, label, _)| (label.clone(), reason(name).to_owned()))
        .collect()
}
/// The Settings sheet supplies its intended terminal focus/scene context.
#[cfg(any(test, all(target_os = "ios", target_abi = "sim")))]
pub(crate) fn catalog_rows(
    terminal: &TerminalView,
    actions: &actions::Actions,
    focused: bool,
) -> Vec<actions::Action> {
    catalog_rows_in_context(terminal, actions, focused, false)
}

pub(crate) fn catalog_rows_in_context(
    terminal: &TerminalView,
    actions: &actions::Actions,
    focused: bool,
    sidebar_forced: bool,
) -> Vec<actions::Action> {
    let mut rows = actions::presentation::command_rows(
        terminal,
        actions,
        actions::presentation::UiContext {
            focused,
            sidebar_forced,
        },
    )
    .into_iter()
    .filter(in_os_menu)
    .collect::<Vec<_>>();
    // iPadOS opens this menu at its top, and it is longer than the screen:
    // among the others the later commands pushed Toggle Sidebar out of sight.
    rows.sort_by_key(|row| actions::came_later(row.info.command));
    rows
}

fn menu_label(
    row: &actions::Action,
    terminal: &TerminalView,
    actions: &actions::Actions,
) -> String {
    let labels = actions::presentation::shortcut_labels(terminal, actions, row);
    let shortcuts = if actions.herdr_prefix && row.info.command != Command::Palette {
        labels.into_iter().take(1).collect()
    } else {
        labels.join(" / ")
    };
    with_shortcut(&row.label, &shortcuts)
}

fn with_shortcut(label: &str, shortcut: &str) -> String {
    if shortcut.is_empty() {
        label.into()
    } else {
        format!("{label}　{shortcut}")
    }
}

/// One OS menu row: (`NativeCommand` name, label, enabled).
pub(crate) type MenuRow = (String, String, bool);
/// The Host and Space menus: title and rows.
type HostMenuRows = Vec<(&'static str, Vec<MenuRow>)>;

#[derive(Clone, Debug, PartialEq, Eq)]
struct AgentPin {
    id: AgentIdentity,
    boot: String,
    generation: u64,
    selection: u64,
    pinned: bool,
}

impl AgentPin {
    fn name(&self) -> &'static str {
        if self.pinned { UNPIN_AGENT } else { PIN_AGENT }
    }

    fn row(&self) -> MenuRow {
        let title = if self.pinned {
            "Unpin Agent"
        } else {
            "Pin Agent"
        };
        (self.name().into(), title.into(), true)
    }
}

fn compose_row(enabled: bool, key_to_program: bool) -> MenuRow {
    let key = if key_to_program {
        ""
    } else {
        compose_sheet::SHORTCUT
    };
    let label = with_shortcut(compose_sheet::LABEL, key);
    (COMPOSE.into(), label, enabled)
}

fn copy_as_one_line_row(enabled: bool, herdr_prefix: bool) -> MenuRow {
    (
        COPY_ONE_LINE.into(),
        with_shortcut(COPY_ONE_LINE_LABEL, if herdr_prefix { "" } else { "⌥⌘C" }),
        enabled,
    )
}

fn menu_item((name, label, enabled): &MenuRow) -> MenuItem {
    MenuItem::action(label.clone(), NativeCommand { name: name.clone() }).disabled(!enabled)
}

fn edit_menu(enabled: bool, herdr_prefix: bool) -> Menu {
    Menu::new("Edit").items([menu_item(&copy_as_one_line_row(enabled, herdr_prefix))])
}

#[derive(Default)]
pub(crate) struct NativeMenus {
    scope: Option<Scope>,
    rows: Vec<MenuRow>,
    copy_as_one_line: bool,
    compose: bool,
    /// ⌘E is the program's (Command key: Ctrl).
    key_to_program: bool,
    herdr_prefix: bool,
    agent_pin: Option<AgentPin>,
    /// The Host and Space menus (L6, Q8): title and (name, label, enabled).
    pub(crate) host_menus: HostMenuRows,
    /// The target the Host and Space menus were built for (S-10).
    menu_scope: MenuScope,
}
impl NativeMenus {
    #[cfg(test)]
    fn refresh(
        &mut self,
        terminal: &TerminalView,
        actions: &actions::Actions,
        focused: bool,
    ) -> bool {
        self.refresh_in_context(terminal, actions, focused, false)
    }

    fn refresh_in_context(
        &mut self,
        terminal: &TerminalView,
        actions: &actions::Actions,
        focused: bool,
        sidebar_forced: bool,
    ) -> bool {
        let scope = Scope::current(terminal, actions, focused, sidebar_forced);
        let rows = catalog_rows_in_context(terminal, actions, focused, sidebar_forced)
            .iter()
            .map(|row| {
                (
                    row.info.name.to_owned(),
                    menu_label(row, terminal, actions),
                    row.available,
                )
            })
            .collect();
        if self.scope.as_ref() == Some(&scope) && self.rows == rows {
            return false;
        }
        self.scope = Some(scope);
        self.rows = rows;
        true
    }

    /// The Host and Space menus (L6): rebuilt when their target or rows change.
    fn refresh_host_menus(
        &mut self,
        scope: MenuScope,
        space_name: &str,
        state: &ChromeState,
        focused: bool,
    ) -> bool {
        let host_menus = host_menu_rows(&scope, space_name, state, focused);
        if self.host_menus == host_menus && self.menu_scope == scope {
            return false;
        }
        self.host_menus = host_menus;
        self.menu_scope = scope;
        true
    }

    /// The target the Host and Space menus were last built for (tests only).
    #[cfg(test)]
    pub(crate) fn menu_scope(&self) -> &MenuScope {
        &self.menu_scope
    }

    /// QA only: the Scope and rows the OS menu is being rebuilt from, for the
    /// `p12-menu-build` record. Everything `refresh` compares is included, so a
    /// rebuild caused by the Scope alone (host, pane, boot, epoch) is visible.
    #[cfg(all(target_os = "ios", target_abi = "sim"))]
    pub(crate) fn p12_build_record(&self) -> serde_json::Value {
        let scope = self.scope.as_ref();
        serde_json::json!({
            "host": scope.map(|s| s.host.as_str()),
            "generation": scope.map(|s| s.generation),
            "boot": scope.map(|s| s.boot.as_str()),
            "workspace": scope.and_then(|s| s.workspace.as_deref()),
            "tab": scope.and_then(|s| s.tab.as_deref()),
            "pane": scope.and_then(|s| s.pane.as_deref()),
            "epoch": scope.map(|s| s.epoch),
            "methods": scope.map(|s| s.methods.len()),
            "palette": scope.map(|s| s.palette),
            "focused": scope.map(|s| s.focused),
            "availability": self.rows.iter().map(|(_, _, enabled)| *enabled).collect::<Vec<_>>(),
        })
    }

    #[cfg(test)]
    fn command_gate(
        &self,
        command: Command,
        from_menu: bool,
        terminal: &TerminalView,
        actions: &actions::Actions,
        focused: bool,
    ) -> crate::Result<()> {
        self.command_gate_in_context(command, from_menu, terminal, actions, focused, false)
    }

    fn command_gate_in_context(
        &self,
        command: Command,
        from_menu: bool,
        terminal: &TerminalView,
        actions: &actions::Actions,
        focused: bool,
        sidebar_forced: bool,
    ) -> crate::Result<()> {
        if !focused {
            return Err(crate::Error::NativeMenu("inactive terminal focus"));
        }
        // Approach C: only a menu selection carries displayed-scope authority.
        // A physical key is a new intent and uses the current catalog state.
        if from_menu
            && self.scope.as_ref()
                != Some(&Scope::current(terminal, actions, focused, sidebar_forced))
        {
            return Err(crate::Error::NativeMenu("displayed menu scope changed"));
        }
        if !catalog_rows_in_context(terminal, actions, focused, sidebar_forced)
            .iter()
            .any(|row| row.info.command == command && row.available)
            && !actions::moves::follows_pane_change(terminal, actions, command)
        {
            return Err(crate::Error::NativeMenu("command unavailable"));
        }
        Ok(())
    }
}

impl Smoke {
    pub(crate) fn run_catalog_command(
        &mut self,
        command: Command,
        menu: Option<&NativeCommand>,
        focused: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> crate::Result<()> {
        self.native_menus.command_gate_in_context(
            command,
            menu.is_some(),
            &self.terminal,
            &self.actions,
            focused,
            self.chrome_state().sidebar_forced,
        )?;
        if command == Command::Palette {
            self.toggle_palette_from(window, cx, crate::palette::Entry::Menu)
        } else {
            self.run_command(command, cx)
        }
    }

    pub(crate) fn install_native_menus(&mut self, window: &Window, cx: &mut Context<Self>) {
        #[cfg(all(target_os = "ios", target_abi = "sim"))]
        if self.p12_qa.freeze {
            return;
        }
        let focused = (self.terminal_focus.is_focused(window)
            || self
                .actions
                .palette
                .session
                .as_ref()
                .is_some_and(|session| session.focus.is_focused(window)))
            && window.is_window_active()
            && !self.input_modal()
            && self.find.is_none()
            && !self.search_open()
            && !self.rename_open();
        let sidebar_forced = self.chrome_state().sidebar_forced;
        let terminal_menu = self.native_menus.refresh_in_context(
            &self.terminal,
            &self.actions,
            focused,
            sidebar_forced,
        );
        let (scope, state) = (self.current_menu_scope(), self.menu_chrome_state());
        let space_name = self.menu_space_name().unwrap_or_default();
        let host_menus = self
            .native_menus
            .refresh_host_menus(scope, &space_name, &state, focused);
        let copy_as_one_line = self.native_copy_as_one_line_available(focused);
        let compose = self.native_compose_available(focused);
        let agent_pin = self.native_agent_pin(focused);
        let herdr_prefix = self.actions.herdr_prefix;
        let key_to_program = actions::later_keys_to_program(&self.terminal);
        let extras_changed = self.native_menus.copy_as_one_line != copy_as_one_line
            || self.native_menus.compose != compose
            || self.native_menus.key_to_program != key_to_program
            || self.native_menus.herdr_prefix != herdr_prefix
            || self.native_menus.agent_pin != agent_pin;
        self.native_menus.copy_as_one_line = copy_as_one_line;
        self.native_menus.compose = compose;
        self.native_menus.key_to_program = key_to_program;
        self.native_menus.herdr_prefix = herdr_prefix;
        self.native_menus.agent_pin = agent_pin;
        if !terminal_menu && !host_menus && !extras_changed {
            return;
        }
        // QA only: `refresh` returned true, so the OS menu is rebuilt below.
        #[cfg(all(target_os = "ios", target_abi = "sim"))]
        self.p12_note_menu_rebuild();
        let pin = self
            .native_menus
            .agent_pin
            .as_ref()
            .map(|pin| menu_item(&pin.row()));
        let items = self
            .native_menus
            .rows
            .iter()
            .map(menu_item)
            .chain([menu_item(&compose_row(compose, key_to_program))])
            .chain(pin);
        // The first GPUI menu joins the application menu. UIKit matches
        // the following "Edit" title to UIMenuEdit in the pinned SDK.
        let mut menus = vec![
            Menu::new("Terminal").items(items),
            edit_menu(copy_as_one_line, herdr_prefix),
        ];
        menus.extend(
            self.native_menus
                .host_menus
                .iter()
                .map(|(title, rows)| Menu::new(*title).items(rows.iter().map(menu_item))),
        );
        let terminal = &self.terminal;
        let reason = |name: &str| -> &'static str {
            let command = match name {
                "rename_tab" => Command::RenameTab,
                "rename_pane" => Command::RenamePane,
                _ => Command::RenameWorkspace,
            };
            crate::shell::rename::herdr2::command_unavailable(terminal, command)
                .unwrap_or(crate::shell::rename::HERDR2)
        };
        let subtitles = rename_subtitles(
            &self.native_menus.rows,
            &self.native_menus.host_menus,
            self.terminal
                .core_mode
                .then_some(&reason as &dyn Fn(&str) -> &'static str),
        );
        #[cfg(target_os = "ios")]
        herdr_uikit::set_menu_subtitles(subtitles);
        #[cfg(not(target_os = "ios"))]
        let _ = subtitles;
        cx.set_menus(menus);
    }

    fn native_compose_available(&self, focused: bool) -> bool {
        focused
            && !self.input_modal()
            && self.terminal.live.connected
            && !self.terminal.reconnect.suspended
    }

    fn native_copy_as_one_line_available(&self, focused: bool) -> bool {
        focused
            && !self.input_modal()
            && !self.new_space_open()
            && !(self.actions.terminal_priority && self.terminal.input.options.command_control)
            && self.handoff.selection.is_some()
    }

    fn native_agent_pin(&self, focused: bool) -> Option<AgentPin> {
        if !focused
            || self.input_modal()
            || self.new_space_open()
            || self.terminal.core_mode
            || !self.terminal.live.connected
        {
            return None;
        }
        let shown = snapshot(&self.terminal.live)?;
        let pane = shown.focused_pane_id.as_ref()?;
        if !shown.agents.iter().any(|agent| agent.pane_id == *pane) {
            return None;
        }
        let id = AgentIdentity {
            host: self.terminal.reconnect.target.clone(),
            kind: HerdrKind::Herdr1,
            pane: pane.clone(),
        };
        Some(AgentPin {
            pinned: self.shell.sidebar.is_agent_pinned(&id, &shown.boot_id),
            id,
            boot: shown.boot_id.clone(),
            generation: self.terminal.link.generation,
            selection: self.board.selection,
        })
    }

    fn run_native_edit(&mut self, focused: bool, cx: &mut Context<Self>) -> crate::Result<()> {
        if !self.native_copy_as_one_line_available(focused)
            || !self.native_menus.copy_as_one_line
            || self.native_menus.scope.as_ref()
                != Some(&Scope::current(
                    &self.terminal,
                    &self.actions,
                    focused,
                    self.chrome_state().sidebar_forced,
                ))
        {
            return Err(crate::Error::NativeMenu("Copy as One Line unavailable"));
        }
        self.copy_selection_as_one_line(cx);
        Ok(())
    }

    fn run_native_pin(
        &mut self,
        name: &str,
        focused: bool,
        cx: &mut Context<Self>,
    ) -> crate::Result<()> {
        let target = self
            .native_agent_pin(focused)
            .filter(|pin| pin.name() == name && Some(pin) == self.native_menus.agent_pin.as_ref())
            .ok_or(crate::Error::NativeMenu(
                "Agent pane changed; reopen the menu",
            ))?;
        self.toggle_sidebar_agent_pin(target.id, &target.boot, target.generation, cx)
    }

    pub(crate) fn native_command_action(
        &mut self,
        action: &NativeCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focused = (self.terminal_focus.is_focused(window)
            || self
                .actions
                .palette
                .session
                .as_ref()
                .is_some_and(|session| session.focus.is_focused(window)))
            && window.is_window_active()
            && !self.input_modal()
            && self.find.is_none()
            && !self.search_open()
            && !self.rename_open();
        #[cfg(all(target_os = "ios", target_abi = "sim"))]
        let receipt = self.p12_menu_begin(&action.name, "native_action", window);
        let result = if action.name == COPY_ONE_LINE {
            self.run_native_edit(focused, cx)
        } else if action.name == COMPOSE {
            if self.native_compose_available(focused) {
                self.open_compose(window, cx);
                Ok(())
            } else {
                Err(crate::Error::NativeMenu("Compose unavailable"))
            }
        } else if matches!(action.name.as_str(), PIN_AGENT | UNPIN_AGENT) {
            self.run_native_pin(&action.name, focused, cx)
        } else if let Some(item) = MenuItemId::from_name(&action.name) {
            // Host / Space (L6): the target shown with the menu must still be
            // the current one (S-10).
            let shown = self.native_menus.menu_scope.clone();
            if focused {
                self.run_menu_item(item, &shown, window, cx)
            } else {
                Err(crate::Error::NativeMenu("inactive terminal focus"))
            }
        } else {
            actions::catalog(&self.terminal)
                .iter()
                .find(|row| row.info.name == action.name)
                .map(|row| row.info.command)
                .ok_or(crate::Error::NativeMenu("unsupported command"))
                .and_then(|command| {
                    self.run_catalog_command(command, Some(action), focused, window, cx)
                })
        };
        #[cfg(all(target_os = "ios", target_abi = "sim"))]
        self.p12_menu_end(Some(receipt), result.is_ok(), "command_gate");
        self.observation.record(serde_json::json!({
            "kind": "native-menu", "name": action.name, "entry": "action",
            "accepted": result.is_ok(), "error": result.as_ref().err().map(ToString::to_string),
        }));
        if let Err(error) = result {
            self.terminal.live.status = error.to_string();
        }
        cx.stop_propagation();
        window.notify_text_input_changed(&self.terminal_focus);
        cx.notify();
    }
}

/// The Host and Space menus' rows for the menu bar. Items name their target
/// ("Reconnect — studio"); every item is disabled without terminal focus.
/// The Host and Space menus' rows; Space items name the space as the
/// sidebar does (`space_name`), not by its workspace id.
fn host_menu_rows(
    scope: &MenuScope,
    space_name: &str,
    state: &ChromeState,
    focused: bool,
) -> HostMenuRows {
    let menus = if crate::shell::demo::is(&scope.host) {
        host_menus::demo_menu_bar
    } else {
        host_menus::menu_bar
    };
    menus(state, scope.space.is_some())
        .into_iter()
        .map(|(title, entries)| {
            let target = if title == host_menus::HOST_MENU {
                scope.host.as_str()
            } else {
                space_name
            };
            let rows = entries
                .into_iter()
                .map(|entry| {
                    let label = host_menus::menu_item_label(entry.item, target);
                    (
                        entry.item.name().to_owned(),
                        label,
                        entry.enabled && focused,
                    )
                })
                .collect();
            (title, rows)
        })
        .collect()
}

#[cfg(test)]
#[path = "native_menus_tests.rs"]
mod tests;
