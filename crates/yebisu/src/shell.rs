//! SH1-157 layout shell (Wave 0 skeleton).
//!
//! The integrator owns this file: it holds the contract-frozen shared types
//! and the module declarations. Each submodule belongs to exactly one stream;
//! docs/layout-contracts.md is the ownership table and the signature list.
//! Every slot here renders nothing or keeps the current UI until its stream
//! fills it.

// keep-sorted start
pub(crate) mod add_host;
pub(crate) mod agent_keys;
pub(crate) mod changes;
pub(crate) mod close_ask;
pub(crate) mod close_items;
pub(crate) mod compose_sheet;
pub(crate) mod demo;
pub(crate) mod disconnect;
pub(crate) mod edge_cues;
pub(crate) mod edit_bar;
pub(crate) mod entry_move;
pub(crate) mod entry_points;
#[cfg(test)]
pub(crate) mod field_mark_tests;
pub(crate) mod files_sheet;
pub(crate) mod filter;
pub(crate) mod fit;
pub(crate) mod footer;
pub(crate) mod forward_sheet;
pub(crate) mod frame;
pub(crate) mod header_swipe;
pub(crate) mod herdr2_frame;
pub(crate) mod host_add;
pub(crate) mod host_menus;
pub(crate) mod host_programs;
pub(crate) mod host_script;
pub(crate) mod hosts_sheet;
pub(crate) mod inbox;
pub(crate) mod jump;
pub(crate) mod key_band;
pub(crate) mod key_hint;
pub(crate) mod list_window;
pub(crate) mod menu_hover;
pub(crate) mod mod_dock;
pub(crate) mod mod_links;
pub(crate) mod mod_panels;
pub(crate) mod mod_windows;
pub(crate) mod mods;
pub(crate) mod mods_list;
pub(crate) mod new_tab_menu;
pub(crate) mod other_pane;
pub(crate) mod overflow_menu;
pub(crate) mod overlay;
pub(crate) mod own_commands;
pub(crate) mod pane_controls;
pub(crate) mod pane_grip;
pub(crate) mod pane_map;
pub(crate) mod prompt_sheet;
pub(crate) mod qa_strip;
pub(crate) mod rail;
pub(crate) mod rail_badges;
pub(crate) mod rename;
pub(crate) mod resume_offer;
pub(crate) mod same_host;
pub(crate) mod scroll_indicator;
pub(crate) mod search;
#[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
pub(crate) mod search_qa;
pub(crate) mod shortcuts;
pub(crate) mod sidebar;
pub(crate) mod sidebar_list;
pub(crate) mod sidebar_status;
pub(crate) mod single_pane;
pub(crate) mod space_close;
pub(crate) mod space_groups;
pub(crate) mod status_bar;
pub(crate) mod style;
pub(crate) mod swipe;
pub(crate) mod tab_history;
pub(crate) mod tab_row;
pub(crate) mod text_size;
pub(crate) mod toast;
mod working_ring;
pub(crate) mod worktree;
// keep-sorted end

#[cfg(test)]
pub(crate) mod shared_doc_rig;

#[cfg(test)]
#[path = "shell/tests.rs"]
mod tests;

/// Which daemon a host connection speaks to (identity key, D8).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum HerdrKind {
    #[default]
    Herdr1,
    Herdr2,
}

/// The five chrome states that `chrome_entry_points_cover_required_set`
/// checks (plan v2 5.1 rule 2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ChromeState {
    pub(crate) kind: HerdrKind,
    pub(crate) connected: bool,
    /// Neither connected nor failed: a Herdr 2 session still being dialed
    /// (no frame yet and its worker has not stopped), or a Herdr 1 link
    /// dialed again after Background under its last frame.
    pub(crate) connecting: bool,
    /// Herdr 2 only: the drawn `default` session's `herdr-app` document is
    /// readable, so its spaces can be renamed (#144 D3).
    pub(crate) herdr2_document: bool,
    pub(crate) selecting: bool,
    /// The selection can go into the compose draft (`edit_bar_quote.rs`).
    pub(crate) quotes: bool,
    pub(crate) sheet_open: bool,
    pub(crate) find_available: bool,
    pub(crate) sidebar_hidden: bool,
    /// The width, not the user, holds the sidebar at the rail: Command-B and
    /// the sidebar toggles cannot change anything (Integration 2, L4 review F1).
    pub(crate) sidebar_forced: bool,
    /// A host is selected: the menu bar's and the popover's Forward port…
    /// have a host to forward from.
    pub(crate) host_selected: bool,
}

impl ChromeState {
    /// Reconnect is offered once a connection is down, not while one dials.
    pub(crate) fn offers_reconnect(&self) -> bool {
        !self.connected && !self.connecting
    }
}

/// A product entry point (plan v2 5.2, the 19-row table).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum EntryAction {
    Hosts,
    Settings,
    NewSpace,
    Paste,
    PasteImage,
    Select,
    Copy,
    Reconnect,
    Find,
    NewTab,
    Split,
    Shortcuts,
    ToggleSidebar,
    ForwardPort,
    Compose,
}

/// Where an entry point lives (plan v2 5.2 legend).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum Place {
    Toolbar,
    InputBand,
    ReturnBand,
    HandoffBand,
    ActionsBand,
    CoreBand,
    SidebarFooter,
    SidebarHeader,
    TabRow,
    OverflowMenu,
    StatusBar,
    Keyboard,
    LongPress,
    EditBar,
    CommandPalette,
    MenuBar,
    Rail,
    HostsSheet,
    QaStrip,
}

/// One reachable entry point; `reason` explains a disabled one (q4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EntryPoint {
    pub(crate) action: EntryAction,
    pub(crate) place: Place,
    pub(crate) enabled: bool,
    pub(crate) reason: Option<&'static str>,
}

/// Per-stream view state, one field per owning stream. A stream adds fields
/// only inside its own struct, so `app.rs` never changes for it.
#[derive(Debug, Default)]
pub(crate) struct ShellState {
    pub(crate) frame: frame::FrameState,
    pub(crate) sidebar: sidebar::SidebarState,
    /// Settings › Sidebar, Buttons (#1179).
    pub(crate) nav_order: crate::settings::nav_order::NavOrder,
    pub(crate) rail: rail::RailState,
    pub(crate) edit_bar: edit_bar::EditBarState,
    pub(crate) shortcuts: shortcuts::ShortcutsState,
    pub(crate) hosts_sheet: hosts_sheet::HostsSheetState,
    pub(crate) single_pane: single_pane::SinglePaneState,
    pub(crate) herdr2: herdr2_frame::Herdr2State,
    pub(crate) hidden_spaces: herdr2_frame::hidden::HiddenSpaces,
    pub(crate) fit: fit::FitState,
    pub(crate) search: search::SearchState,
    pub(crate) rename: rename::RenameState,
    pub(crate) forward_sheet: forward_sheet::ForwardSheetState,
    pub(crate) changes: changes::ChangesState,
    pub(crate) resume_offer: resume_offer::ResumeOfferState,
    pub(crate) files_sheet: files_sheet::FilesSheetState,
    /// Herdr 2's Close Pane question and Resize mode (N panes).
    pub(crate) panes: pane_controls::PaneControlsState,
    /// The question before a tab or a terminal closes (F25, F26).
    pub(crate) close: close_ask::CloseState,
    /// The key for what a tap just did.
    pub(crate) key_hint: key_hint::KeyHintState,
    /// Option held to see the agents' numbers.
    pub(crate) agent_keys: agent_keys::AgentKeysState,
    /// Issue #137 PR 5: the scroll thumb of each list.
    pub(crate) indicators: scroll_indicator::Indicators,
    /// The tab strip's place, and the tab it last brought into view.
    pub(crate) tab_strip: tab_row::reveal::TabStrip,
    /// The tabs shown before, for Back and Forward.
    pub(crate) tab_history: tab_history::TabHistory,
    /// Whether the window is still changing its size.
    pub(crate) settle: crate::terminal_view::settle::Settle,
    /// Which rows have more past an edge.
    pub(crate) edges: edge_cues::EdgeCues,
    /// #238 E-1 spike: the mod scene drawn in M2.
    pub(crate) mod_view: crate::mod_view::ModViewState,
    pub(crate) mod_windows: mod_windows::ModWindows,
    /// Which mod the dock shows, for each space.
    pub(crate) mod_panels: mod_panels::Panels,
    // The official app's features (docs/parity.md), one field per stream.
    /// Settings › Key bar while it is open.
    pub(crate) key_rows: crate::settings_sheet::KeyRowsView,
    pub(crate) inbox: inbox::InboxState,
    pub(crate) swipe: swipe::SwipeState,
    pub(crate) compose: compose_sheet::ComposeState,
    pub(crate) pane_map: pane_map::PaneMapState,
    pub(crate) demo: demo::DemoState,
    /// The + button's menu, the person's own commands, and the sheet that
    /// asks for a line or two of text.
    pub(crate) new_tab: new_tab_menu::NewTabMenuState,
    pub(crate) own_commands: own_commands::Store,
    pub(crate) host_programs: host_programs::HostPrograms,
    pub(crate) prompt: Option<prompt_sheet::Prompt>,
    pub(crate) worktree: worktree::WorktreeState,
}
