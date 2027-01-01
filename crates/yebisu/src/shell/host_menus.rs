//! L6: Host / Space menus in the menu bar and on long press (Q8). Owner: L6.
//!
//! The menu bar (`native_menus.rs`) and the long-press menus of the sidebar's
//! host and space rows list the same items, built here from one item table
//! per menu. A menu remembers the target it was shown for ([`MenuScope`]);
//! a pick whose target has changed since is refused (S-10), with the same
//! strength as the displayed-scope check of the Terminal menu
//! (`NativeMenus::command_gate`).
use super::{ChromeState, HerdrKind};
use crate::{app::Smoke, board::snapshot};
use gpui::{Context, Window};

pub(crate) const HOST_MENU: &str = "Host";
pub(crate) const SPACE_MENU: &str = "Space";
const ALREADY_CONNECTED: &str = "Already connected";
const NOT_CONNECTED: &str = "Not connected";
const HERDR1_NO_DETACH: &str = "Herdr 1 sessions stay attached";
const HERDR2_NO_NEW_TAB: &str = "New tab is not available on Herdr 2";
const NO_SPACE: &str = "No space selected";
const SHEET_OPEN: &str = "Close the sheet first";
const EDIT_UNFENCED: &str = "Disconnect first: the Hosts sheet does not hold the keyboard yet";
const OTHER_HOST: &str = "Select this host first";
/// The menu bar's Forward port… with no selected host to forward from.
pub(crate) const NO_HOST: &str = "Select a host first";
const OTHER_SPACE: &str = "Open this space first";
/// Herdr 2 renames the spaces of a readable `herdr-app` document only (#144 D3).
const HERDR2_NO_RENAME: &str = super::rename::herdr2::NO_DOCUMENT;
/// Herdr 2 closes the spaces of a readable `herdr-app` document only (#231).
const HERDR2_NO_CLOSE: &str = crate::core::NO_CLOSE_DOCUMENT;

/// Whether the Hosts sheet fences terminal input while it is open (A6 of
/// the 2026-11-18 contract amendments, L2b patch 02). Integration 2 landed
/// A6 with L2b, so Host › Edit opens the sheet over a live terminal and
/// hands it the keys (`hand_keys_to_sheet`), as footer Hosts does.
pub(crate) const HOSTS_SHEET_FENCED: bool = true;
/// Host and space names longer than this end in "…" in menu items.
pub(crate) const MENU_NAME_MAX: usize = 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HostMenuItem {
    Reconnect,
    Detach,
    Edit,
    /// Opens the forward sheet for the host (issue 140). Unlike the others
    /// it works on any saved host's row, connected or not (owner decision 7).
    ForwardPort,
    /// Ends the demo herd; only in the demo host's menus (`demo.rs`).
    LeaveDemo,
    /// Shows the spaces hidden on this iPad again. Only on a host row's menu,
    /// while there are any (`herdr2_frame/hidden.rs`).
    ShowHidden,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SpaceMenuItem {
    NewTab,
    Detach,
    /// What git sees changed in the space's folder (`changes.rs`).
    Changes,
    Rename,
    /// Closes the row's space (#231): its tabs and what runs in them. Only
    /// on a space row's menu, which knows the row (`space_close.rs`).
    Close,
    /// Puts away the row of a host that is not connected, on this iPad only.
    /// Only on such a row's menu (`herdr2_frame/hidden.rs`).
    Hide,
}

/// Menu bar order of the Host menu.
const HOST_MENU_ITEMS: [HostMenuItem; 4] = [
    HostMenuItem::Reconnect,
    HostMenuItem::Detach,
    HostMenuItem::Edit,
    HostMenuItem::ForwardPort,
];
/// Long press of a host row (Q8: the same items as the menu bar).
const HOST_LONG_PRESS: [HostMenuItem; 4] = [
    HostMenuItem::Reconnect,
    HostMenuItem::Detach,
    HostMenuItem::Edit,
    HostMenuItem::ForwardPort,
];
/// Menu bar order of the Space menu.
const SPACE_MENU_ITEMS: [SpaceMenuItem; 4] = [
    SpaceMenuItem::NewTab,
    SpaceMenuItem::Detach,
    SpaceMenuItem::Changes,
    SpaceMenuItem::Rename,
];
/// Long press (or a secondary click, #231) of a space row (Q8).
const SPACE_LONG_PRESS: [SpaceMenuItem; 5] = [
    SpaceMenuItem::NewTab,
    SpaceMenuItem::Detach,
    SpaceMenuItem::Changes,
    SpaceMenuItem::Rename,
    SpaceMenuItem::Close,
];

impl HostMenuItem {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Reconnect => "Reconnect",
            Self::Detach => "Detach",
            Self::Edit => "Edit",
            Self::ForwardPort => "Forward port…",
            Self::LeaveDemo => super::demo::LEAVE,
            Self::ShowHidden => "Show hidden spaces",
        }
    }
    /// The `NativeCommand` name of the menu bar item.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Reconnect => "host.reconnect",
            Self::Detach => "host.detach",
            Self::Edit => "host.edit",
            Self::ForwardPort => "host.forward_port",
            Self::LeaveDemo => "host.leave_demo",
            Self::ShowHidden => "host.show_hidden",
        }
    }
}

impl SpaceMenuItem {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::NewTab => "New tab",
            Self::Detach => "Detach",
            Self::Changes => "Changes",
            Self::Rename => "Rename Space",
            Self::Close => "Close Space",
            Self::Hide => "Hide on this iPad",
        }
    }
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::NewTab => "space.new_tab",
            Self::Detach => "space.detach",
            Self::Changes => "space.changes",
            Self::Rename => "space.rename",
            Self::Close => "space.close",
            Self::Hide => "space.hide",
        }
    }
}

/// One Host or Space item, wherever it is listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MenuItemId {
    Host(HostMenuItem),
    Space(SpaceMenuItem),
}

impl MenuItemId {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Host(item) => item.label(),
            Self::Space(item) => item.label(),
        }
    }
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Host(item) => item.name(),
            Self::Space(item) => item.name(),
        }
    }
    /// The item a `NativeCommand` name stands for; `None` for catalog names.
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        HOST_MENU_ITEMS
            .into_iter()
            .chain([HostMenuItem::LeaveDemo])
            .map(Self::Host)
            .chain(SPACE_MENU_ITEMS.into_iter().map(Self::Space))
            .find(|item| item.name() == name)
    }
}

/// A listed item: enabled, or disabled with its reason (q4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MenuEntry {
    pub(crate) item: MenuItemId,
    pub(crate) enabled: bool,
    pub(crate) reason: Option<&'static str>,
}

fn entry(item: MenuItemId, enabled: bool, reason: &'static str) -> MenuEntry {
    MenuEntry {
        item,
        enabled,
        reason: (!enabled).then_some(reason),
    }
}

fn host_entry(item: HostMenuItem, state: &ChromeState) -> MenuEntry {
    let id = MenuItemId::Host(item);
    if state.sheet_open {
        return entry(id, false, SHEET_OPEN);
    }
    match item {
        HostMenuItem::Reconnect => entry(id, !state.connected, ALREADY_CONNECTED),
        HostMenuItem::Detach => match state.kind {
            HerdrKind::Herdr1 => entry(id, false, HERDR1_NO_DETACH),
            HerdrKind::Herdr2 => entry(id, state.connected, NOT_CONNECTED),
        },
        HostMenuItem::Edit => entry(id, HOSTS_SHEET_FENCED || !state.connected, EDIT_UNFENCED),
        // Herdr 1 or 2, connected or not: the forward has its own connection.
        // Show hidden spaces is listed only while it can run.
        HostMenuItem::ForwardPort | HostMenuItem::LeaveDemo | HostMenuItem::ShowHidden => {
            entry(id, true, SHEET_OPEN)
        }
    }
}

/// The demo host's items: there is nothing to edit or forward, and Leave demo
/// works on its row whichever host is selected.
fn demo_entries(entries: Vec<MenuEntry>, state: &ChromeState) -> Vec<MenuEntry> {
    let entries = entries.into_iter().map(|e| match e.item {
        MenuItemId::Host(HostMenuItem::Edit | HostMenuItem::ForwardPort) => {
            entry(e.item, false, super::demo::NO_NETWORK)
        }
        _ => e,
    });
    entries
        .chain([host_entry(HostMenuItem::LeaveDemo, state)])
        .collect()
}

fn space_entry(item: SpaceMenuItem, state: &ChromeState, has_space: bool) -> MenuEntry {
    let id = MenuItemId::Space(item);
    if state.sheet_open {
        return entry(id, false, SHEET_OPEN);
    }
    if !has_space {
        return entry(id, false, NO_SPACE);
    }
    match (item, state.kind) {
        (SpaceMenuItem::NewTab, HerdrKind::Herdr1) => entry(id, state.connected, NOT_CONNECTED),
        (SpaceMenuItem::NewTab, HerdrKind::Herdr2) if state.herdr2_document => {
            entry(id, state.connected, NOT_CONNECTED)
        }
        (SpaceMenuItem::NewTab, HerdrKind::Herdr2) => entry(id, false, HERDR2_NO_NEW_TAB),
        (SpaceMenuItem::Detach, HerdrKind::Herdr1) => entry(id, false, HERDR1_NO_DETACH),
        (SpaceMenuItem::Detach, HerdrKind::Herdr2) => entry(id, state.connected, NOT_CONNECTED),
        // Read over a connection of its own, on Herdr 1 and 2 alike.
        (SpaceMenuItem::Changes, _) => entry(id, state.connected, NOT_CONNECTED),
        (SpaceMenuItem::Rename, HerdrKind::Herdr1) => entry(id, state.connected, NOT_CONNECTED),
        (SpaceMenuItem::Rename, HerdrKind::Herdr2) if state.herdr2_document => {
            entry(id, state.connected, NOT_CONNECTED)
        }
        (SpaceMenuItem::Rename, HerdrKind::Herdr2) => entry(id, false, HERDR2_NO_RENAME),
        (SpaceMenuItem::Close, HerdrKind::Herdr1) => entry(id, state.connected, NOT_CONNECTED),
        (SpaceMenuItem::Close, HerdrKind::Herdr2) if state.herdr2_document => {
            entry(id, state.connected, NOT_CONNECTED)
        }
        (SpaceMenuItem::Close, HerdrKind::Herdr2) => entry(id, false, HERDR2_NO_CLOSE),
        // Listed only while it can run.
        (SpaceMenuItem::Hide, _) => entry(id, true, NOT_CONNECTED),
    }
}

/// The menu bar's menus while the selected host is the demo's.
pub(crate) fn demo_menu_bar(
    state: &ChromeState,
    has_space: bool,
) -> Vec<(&'static str, Vec<MenuEntry>)> {
    let mut menus = menu_bar(state, has_space);
    for (menu, entries) in &mut menus {
        if *menu == HOST_MENU {
            *entries = demo_entries(std::mem::take(entries), state);
        }
    }
    menus
}

/// The menu bar's Host and Space menus, in order (Q8).
pub(crate) fn menu_bar(
    state: &ChromeState,
    has_space: bool,
) -> Vec<(&'static str, Vec<MenuEntry>)> {
    vec![
        (
            HOST_MENU,
            HOST_MENU_ITEMS
                .into_iter()
                .map(|item| match item {
                    // The menu bar's item forwards from the selected host.
                    HostMenuItem::ForwardPort if !state.host_selected && !state.sheet_open => {
                        entry(MenuItemId::Host(item), false, NO_HOST)
                    }
                    _ => host_entry(item, state),
                })
                .collect(),
        ),
        (
            SPACE_MENU,
            SPACE_MENU_ITEMS
                .into_iter()
                .map(|item| space_entry(item, state, has_space))
                .collect(),
        ),
    ]
}

/// The long-press menu of a host row whose host is in `state`.
pub(crate) fn host_long_press(state: &ChromeState) -> Vec<MenuEntry> {
    HOST_LONG_PRESS
        .into_iter()
        .map(|item| host_entry(item, state))
        .collect()
}

/// The long-press menu of a space row (a row always names its space).
pub(crate) fn space_long_press(state: &ChromeState) -> Vec<MenuEntry> {
    SPACE_LONG_PRESS
        .into_iter()
        .map(|item| space_entry(item, state, true))
        .collect()
}

/// `entries` with every item disabled for `reason`: the row pressed is not
/// the target the items would run on. Forward port… keeps its own state: it
/// runs on the row's host, whichever host is selected (owner decision 7).
fn elsewhere(entries: Vec<MenuEntry>, reason: &'static str) -> Vec<MenuEntry> {
    entries
        .into_iter()
        .map(|e| match e.item {
            MenuItemId::Host(HostMenuItem::ForwardPort) => e,
            item => entry(item, false, reason),
        })
        .collect()
}

/// The long-press menu of the host row for `row` while `current` is the
/// selected target (review S4). The items run on the selected host, so a
/// row of another host lists them disabled, with the reason; Forward port…
/// runs on the row's own host and stays as it is.
pub(crate) fn host_long_press_for(
    state: &ChromeState,
    row: &str,
    current: &MenuScope,
) -> Vec<MenuEntry> {
    let mut entries = host_long_press(state);
    if row.is_empty() || row != current.host {
        entries = elsewhere(entries, OTHER_HOST);
    }
    if super::demo::is(row) {
        entries = demo_entries(entries, state);
    }
    entries
}

/// The long-press menu of the space row `row` (its host and space) while
/// `current` is the selected target: another host's or space's row lists
/// the items disabled, since they would run on the focused space.
pub(crate) fn space_long_press_for(
    state: &ChromeState,
    row: &MenuScope,
    current: &MenuScope,
) -> Vec<MenuEntry> {
    let entries = space_long_press(state);
    if row.host.is_empty() || row.host != current.host {
        return elsewhere(entries, OTHER_HOST);
    }
    if row.space.is_none() || row.space != current.space {
        // New tab, Rename and Close need no open space (the host's requests
        // name any space of it), and Changes only reads the row's folder, so
        // they stay usable on another space's row; New tab leaves the open
        // space open (herdr-app #1513).
        return entries
            .into_iter()
            .map(|e| match e.item {
                MenuItemId::Space(
                    SpaceMenuItem::Changes
                    | SpaceMenuItem::NewTab
                    | SpaceMenuItem::Rename
                    | SpaceMenuItem::Close,
                ) => e,
                item => entry(item, false, OTHER_SPACE),
            })
            .collect();
    }
    entries
}

/// A Herdr 2 row the document does not hold: Rename disabled with its
/// reason; Close disabled with `close`, its own reason, or, for the
/// connected `space-<ms>` row (`close` is `None`, #249), enabled while the
/// host is connected.
pub(crate) fn refuse_document_items(
    entries: &mut [MenuEntry],
    state: &ChromeState,
    close: Option<&'static str>,
) {
    for e in entries.iter_mut() {
        match e.item {
            MenuItemId::Space(SpaceMenuItem::NewTab) => {
                *e = entry(e.item, false, OTHER_SPACE);
            }
            MenuItemId::Space(SpaceMenuItem::Rename) => {
                *e = entry(e.item, false, super::rename::herdr2::NOT_IN_DOCUMENT);
            }
            MenuItemId::Space(SpaceMenuItem::Close) => {
                *e = match close {
                    Some(reason) => entry(e.item, false, reason),
                    None => entry(e.item, state.connected, NOT_CONNECTED),
                };
            }
            _ => {}
        }
    }
}

/// A space whose folder is not known (a Herdr 2 session outside the
/// document): there is nothing to read changes from.
pub(crate) fn refuse_changes(entries: &mut [MenuEntry]) {
    for e in entries.iter_mut().filter(|e| e.enabled) {
        if e.item == MenuItemId::Space(SpaceMenuItem::Changes) {
            *e = entry(e.item, false, super::changes::NO_SPACE_FOLDER);
        }
    }
}

/// Whether a Rename shown for `shown` may still run: the same host, and its
/// space (any space, not only the focused one) still in the snapshot.
pub(crate) fn rename_scope_valid(
    shown: &MenuScope,
    current: &MenuScope,
    space_exists: bool,
) -> bool {
    !shown.host.is_empty() && shown.host == current.host && shown.space.is_some() && space_exists
}

/// A long-press item's label: Rename edits the row's own name ("Rename…");
/// the others name their target as the menu bar does.
pub(crate) fn long_press_label(item: MenuItemId, target: &str) -> String {
    if item == MenuItemId::Space(SpaceMenuItem::Rename) {
        "Rename…".to_owned()
    } else {
        menu_item_label(item, target)
    }
}

/// `name` cut to [`MENU_NAME_MAX`] characters, ending in "…" when cut,
/// without the characters that could reorder the text around it.
pub(crate) fn menu_name(name: &str) -> String {
    let safe = || {
        name.chars()
            .filter(|c| !sheprd_client::text::unsafe_char(*c))
    };
    if safe().count() <= MENU_NAME_MAX {
        return safe().collect();
    }
    let mut cut: String = safe().take(MENU_NAME_MAX - 1).collect();
    cut.push('…');
    cut
}

/// The menu bar label of an item: its name and its target, e.g.
/// "Reconnect — studio".
pub(crate) fn menu_item_label(item: MenuItemId, target: &str) -> String {
    let target = super::demo::name(target).unwrap_or(target);
    if target.is_empty() || item == MenuItemId::Host(HostMenuItem::LeaveDemo) {
        item.label().to_owned()
    } else {
        format!("{} — {}", item.label(), menu_name(target))
    }
}

/// The target captured when a menu was shown (S-10).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct MenuScope {
    pub(crate) host: String,
    pub(crate) space: Option<String>,
}

/// Whether an item shown for `shown` may still run against `current`.
/// A Host item is shown with `space: None` and needs the same host; a Space
/// item also needs the same space. An empty host never runs.
pub(crate) fn scope_still_valid(shown: &MenuScope, current: &MenuScope) -> bool {
    !shown.host.is_empty()
        && shown.host == current.host
        && (shown.space.is_none() || shown.space == current.space)
}

/// The host an Edit pick opens: the host the menu was shown for, while it
/// is still the selected host.
pub(crate) fn edit_target(shown: &MenuScope, current: &MenuScope) -> Option<String> {
    let host = MenuScope {
        host: shown.host.clone(),
        space: None,
    };
    scope_still_valid(&host, current).then(|| shown.host.clone())
}

impl Smoke {
    /// The selected host and its focused space, as the menus see them now.
    pub(crate) fn current_menu_scope(&self) -> MenuScope {
        MenuScope {
            host: self.terminal.reconnect.target.clone(),
            space: snapshot(&self.terminal.live).and_then(|s| s.focused_workspace_id.clone()),
        }
    }

    /// The focused space's name for the Space menu's labels, as the
    /// sidebar writes it: "Space N · label", or "Space N" without a label.
    pub(crate) fn menu_space_name(&self) -> Option<String> {
        let shown = snapshot(&self.terminal.live)?;
        let id = shown.focused_workspace_id.as_ref()?;
        let space = shown.workspaces.iter().find(|w| &w.workspace_id == id)?;
        let label = self.shown_name(
            &shown.boot_id,
            &super::rename::RenameObject::Space(id.clone()),
            space.label.clone(),
        );
        Some(if label.is_empty() {
            format!("Space {}", space.number)
        } else {
            format!("Space {} · {}", space.number, label)
        })
    }

    /// The chrome state the Host and Space menus are built from.
    pub(crate) fn menu_chrome_state(&self) -> ChromeState {
        ChromeState {
            kind: if self.terminal.core_mode {
                HerdrKind::Herdr2
            } else {
                HerdrKind::Herdr1
            },
            connected: self.terminal.live.connected,
            herdr2_document: self.terminal.core_mode && self.doc_names().is_some(),
            sheet_open: self.settings_modal
                || self.hosts_sheet_modal()
                || self.forward_sheet_open()
                || self.compose_open()
                || self.changes_open()
                || self.prompt_open()
                || self.files_sheet_open(),
            host_selected: !self.terminal.reconnect.target.is_empty(),
            ..ChromeState::default()
        }
    }

    /// Whether the space a Rename or Close was shown for is still there:
    /// on Herdr 2 a space of the document (#144 D3), on Herdr 1 any space
    /// of the selected host's snapshot.
    pub(crate) fn shown_space_exists(&self, shown: &MenuScope) -> bool {
        if self.terminal.core_mode {
            shown.space.clone().is_some_and(|space| {
                let object = self.herdr2_object(super::rename::RenameObject::Space(space));
                self.doc_names().is_some_and(|doc| doc.holds(&object))
            })
        } else {
            snapshot(&self.terminal.live).is_some_and(|s| {
                s.workspaces
                    .iter()
                    .any(|w| Some(&w.workspace_id) == shown.space.as_ref())
            })
        }
    }

    /// Run a Host or Space item shown for `shown`. Refuses a changed target
    /// (S-10) and a disabled item; the caller reports the error.
    pub(crate) fn run_menu_item(
        &mut self,
        item: MenuItemId,
        shown: &MenuScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> crate::Result<()> {
        if item == MenuItemId::Host(HostMenuItem::ForwardPort) {
            return self.run_forward_port(shown, window, cx);
        }
        if super::demo::is(&shown.host) {
            if self.menu_chrome_state().sheet_open {
                return Err(crate::Error::NativeMenu("menu item unavailable"));
            }
            match item {
                MenuItemId::Host(HostMenuItem::LeaveDemo) if self.shell.demo.running() => {
                    self.leave_demo(window, cx);
                    return Ok(());
                }
                MenuItemId::Host(HostMenuItem::Edit) => {
                    return Err(crate::Error::NativeMenu(super::demo::NO_NETWORK));
                }
                _ => {}
            }
        }
        let current = self.current_menu_scope();
        // A row's New tab opens in that row's space, wherever the user is.
        if item == MenuItemId::Space(SpaceMenuItem::NewTab) && *shown != current {
            return self.start_tab_in(shown, Vec::new());
        }
        let target = match item {
            MenuItemId::Host(_) => MenuScope {
                host: shown.host.clone(),
                space: None,
            },
            MenuItemId::Space(_) => shown.clone(),
        };
        if shown.space.is_none() && matches!(item, MenuItemId::Space(_)) {
            return Err(crate::Error::NativeMenu("no space was shown"));
        }
        if matches!(
            item,
            MenuItemId::Space(SpaceMenuItem::Changes | SpaceMenuItem::Rename)
        ) {
            if !rename_scope_valid(shown, &current, self.shown_space_exists(shown)) {
                return Err(crate::Error::NativeMenu("menu target changed"));
            }
        } else if !scope_still_valid(&target, &current) {
            return Err(crate::Error::NativeMenu("menu target changed"));
        }
        let state = self.menu_chrome_state();
        let enabled = match item {
            MenuItemId::Host(item) => host_entry(item, &state).enabled,
            MenuItemId::Space(item) => space_entry(item, &state, current.space.is_some()).enabled,
        };
        if !enabled {
            return Err(crate::Error::NativeMenu("menu item unavailable"));
        }
        match item {
            MenuItemId::Host(HostMenuItem::Reconnect) => {
                if self.terminal.live.version_mismatch.get().is_some() {
                    return Err(crate::Error::NativeMenu("version mismatch"));
                }
                self.connect_terminal(cx);
            }
            MenuItemId::Host(HostMenuItem::Detach) | MenuItemId::Space(SpaceMenuItem::Detach) => {
                self.detach_core_and_blur(window, cx);
            }
            MenuItemId::Host(HostMenuItem::Edit) => {
                let host = edit_target(shown, &current)
                    .ok_or(crate::Error::NativeMenu("menu target changed"))?;
                self.shell.shortcuts.edit_host = Some(host);
                if self.open_hosts(cx) {
                    // The footer's path (L2b): the sheet takes the keys from
                    // a live terminal (A6 item 2, review 9714 F1).
                    self.hand_keys_to_sheet(window, cx);
                } else {
                    // Without the Hosts sheet, Settings holds the hosts page.
                    self.begin_settings_modal(window, cx);
                }
            }
            MenuItemId::Space(SpaceMenuItem::NewTab) => {
                self.run_action(sheprd_commands::Command::Tab)?;
            }
            MenuItemId::Space(SpaceMenuItem::Changes) => {
                return self.open_changes(shown, window, cx);
            }
            // The row's menu runs them (`pick_long_press`), with the row.
            MenuItemId::Host(HostMenuItem::ShowHidden)
            | MenuItemId::Space(SpaceMenuItem::Close | SpaceMenuItem::Hide) => {
                return Err(crate::Error::NativeMenu("this item needs its row"));
            }
            MenuItemId::Space(SpaceMenuItem::Rename) => {
                crate::qa_ax::count("space_menu_rename");
                let space = shown
                    .space
                    .clone()
                    .ok_or(crate::Error::NativeMenu("no space was shown"))?;
                let target = self
                    .rename_target(super::rename::RenameObject::Space(space))
                    .ok_or(crate::Error::NativeMenu("menu target changed"))?;
                self.begin_rename(target, super::rename::RenameAnchor::SpaceRow);
            }
            MenuItemId::Host(HostMenuItem::ForwardPort) => {
                return self.run_forward_port(shown, window, cx);
            }
            MenuItemId::Host(HostMenuItem::LeaveDemo) => {
                return Err(crate::Error::NativeMenu("menu target changed"));
            }
        }
        Ok(())
    }

    /// Forward port… shown for `shown.host`. It is not held to the selected
    /// host (S-10 asks the shown target to be the current one): the host
    /// it was shown for must still be saved, and no sheet may be open.
    fn run_forward_port(
        &mut self,
        shown: &MenuScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> crate::Result<()> {
        if shown.host.is_empty() || !self.setup.hosts.contains(&shown.host) {
            return Err(crate::Error::NativeMenu("menu target changed"));
        }
        if self.menu_chrome_state().sheet_open {
            return Err(crate::Error::NativeMenu("menu item unavailable"));
        }
        self.open_forward_sheet(shown.host.clone(), window, cx);
        Ok(())
    }
}

#[cfg(test)]
#[path = "host_menus_tests.rs"]
mod tests;
