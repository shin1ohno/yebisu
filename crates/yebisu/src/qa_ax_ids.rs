//! Every QA accessibility identifier, in one place.
//!
//! XCTest finds a marked control by one of these strings. Each constant
//! here (except `STATE`, which the app root publishes) must be passed to
//! `qa_ax::mark` somewhere, and every identifier a Swift test names must be
//! defined here: scripts/ios/qa-ax-ids-check.py checks both directions.
//! Names are `qa.<screen or area>.<control>`.

/// The state element; its value is one line of JSON (`layer::state_json`).
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(dead_code, reason = "only the Simulator's UIKit layer names it")
)]
pub(crate) const STATE: &str = "qa.state";
/// Command palette controls and catalog-backed command rows.
pub(crate) const PALETTE_STATUS: &str = "qa.palette.status";
pub(crate) const PALETTE_PANEL: &str = "qa.palette.panel";
pub(crate) const PALETTE_FIELD: &str = "qa.palette.field";
pub(crate) const PALETTE_CLOSE: &str = "qa.palette.close";
pub(crate) const PALETTE_BACKDROP: &str = "qa.palette.backdrop";
pub(crate) const PALETTE_SETTINGS: &str = "qa.palette.settings";
pub(crate) const PALETTE_MISSING_TABS: &str = "qa.palette.missing-tabs";
pub(crate) const PALETTE_ROW_TAB: &str = "qa.palette.row.tab";
pub(crate) const PALETTE_ROW_CLOSE_TAB: &str = "qa.palette.row.close-tab";
pub(crate) const PALETTE_ROW_NEXT_TAB: &str = "qa.palette.row.next-tab";
pub(crate) const PALETTE_ROW_PREVIOUS_TAB: &str = "qa.palette.row.previous-tab";
pub(crate) const PALETTE_ROW_RENAME_TAB: &str = "qa.palette.row.rename-tab";
pub(crate) const PALETTE_ROW_TAB_1: &str = "qa.palette.row.tab-1";
pub(crate) const PALETTE_ROW_TAB_2: &str = "qa.palette.row.tab-2";
pub(crate) const PALETTE_ROW_TAB_3: &str = "qa.palette.row.tab-3";
pub(crate) const PALETTE_ROW_TAB_4: &str = "qa.palette.row.tab-4";
pub(crate) const PALETTE_ROW_TAB_5: &str = "qa.palette.row.tab-5";
pub(crate) const PALETTE_ROW_TAB_6: &str = "qa.palette.row.tab-6";
pub(crate) const PALETTE_ROW_TAB_7: &str = "qa.palette.row.tab-7";
pub(crate) const PALETTE_ROW_TAB_8: &str = "qa.palette.row.tab-8";
pub(crate) const PALETTE_ROW_TAB_9: &str = "qa.palette.row.tab-9";
pub(crate) const PALETTE_ROW_SPLIT_RIGHT: &str = "qa.palette.row.split-right";
pub(crate) const PALETTE_ROW_SPLIT_DOWN: &str = "qa.palette.row.split-down";
pub(crate) const PALETTE_ROW_CLOSE_PANE: &str = "qa.palette.row.close-pane";
pub(crate) const PALETTE_ROW_NEXT_PANE: &str = "qa.palette.row.next-pane";
pub(crate) const PALETTE_ROW_PREVIOUS_PANE: &str = "qa.palette.row.previous-pane";
pub(crate) const PALETTE_ROW_FOCUS_LEFT: &str = "qa.palette.row.focus-left";
pub(crate) const PALETTE_ROW_FOCUS_RIGHT: &str = "qa.palette.row.focus-right";
pub(crate) const PALETTE_ROW_FOCUS_UP: &str = "qa.palette.row.focus-up";
pub(crate) const PALETTE_ROW_FOCUS_DOWN: &str = "qa.palette.row.focus-down";
pub(crate) const PALETTE_ROW_ZOOM: &str = "qa.palette.row.zoom";
pub(crate) const PALETTE_ROW_RENAME_PANE: &str = "qa.palette.row.rename-pane";
pub(crate) const PALETTE_ROW_RESIZE_MODE: &str = "qa.palette.row.resize-mode";
pub(crate) const PALETTE_ROW_RESIZE_LEFT: &str = "qa.palette.row.resize-left";
pub(crate) const PALETTE_ROW_RESIZE_RIGHT: &str = "qa.palette.row.resize-right";
pub(crate) const PALETTE_ROW_RESIZE_UP: &str = "qa.palette.row.resize-up";
pub(crate) const PALETTE_ROW_RESIZE_DOWN: &str = "qa.palette.row.resize-down";
pub(crate) const PALETTE_ROW_WORKSPACE: &str = "qa.palette.row.workspace";
pub(crate) const PALETTE_ROW_RENAME_WORKSPACE: &str = "qa.palette.row.rename-workspace";
pub(crate) const PALETTE_ROW_FIND: &str = "qa.palette.row.find";
pub(crate) const PALETTE_ROW_COPY_MODE: &str = "qa.palette.row.copy-mode";
pub(crate) const PALETTE_ROW_TOGGLE_SIDEBAR: &str = "qa.palette.row.toggle-sidebar";
pub(crate) const PALETTE_ROW_ZOOM_IN: &str = "qa.palette.row.zoom-in";
pub(crate) const PALETTE_ROW_ZOOM_OUT: &str = "qa.palette.row.zoom-out";
pub(crate) const PALETTE_ROW_ZOOM_RESET: &str = "qa.palette.row.zoom-reset";

/// The P0 smoke screen's "Tap / type" control (the S1 self-test presses it).
pub(crate) const P0_TAP: &str = "qa.p0.tap";
/// The key block's "QA injected key provider" line (shell/hosts_sheet/view.rs,
/// `key_block`): drawn only after the injected key provider passed its view
/// preflight, so finding it is the P2 provider check.
pub(crate) const KEYS_PROVIDER: &str = "qa.keys.provider";
/// The key block's "Read or initialize device key" button.
pub(crate) const KEYS_READ: &str = "qa.keys.read";
/// The key block's "Copy authorized_keys line" button.
pub(crate) const KEYS_COPY: &str = "qa.keys.copy";
/// The tab row's "…" button that opens and closes the overflow menu
/// (shell/tab_row.rs, `shell-more`).
pub(crate) const TABS_MORE: &str = "qa.tabs.more";
/// Controls for the compact sidebar and the first two pane pages.
pub(crate) const COMPACT_MENU: &str = "qa.compact.menu";
pub(crate) const COMPACT_DRAWER_CLOSE: &str = "qa.compact.drawer.close";
pub(crate) const PAGER_PANE_1: &str = "qa.pager.pane.1";
pub(crate) const PAGER_PANE_2: &str = "qa.pager.pane.2";
/// The overflow menu's items (shell/overflow_menu.rs, `OverflowItem`), one
/// per item in `OverflowItem` order.
pub(crate) const MENU_COMPOSE: &str = "qa.menu.compose";
pub(crate) const MENU_PASTE: &str = "qa.menu.paste";
pub(crate) const MENU_PASTE_IMAGE: &str = "qa.menu.paste-image";
pub(crate) const MENU_SELECT_TEXT: &str = "qa.menu.select-text";
pub(crate) const MENU_COPY: &str = "qa.menu.copy";
pub(crate) const MENU_QUOTE: &str = "qa.menu.quote";
/// The floating selection edit bar buttons.
pub(crate) const EDIT_BAR_COPY: &str = "qa.edit-bar.copy";
pub(crate) const EDIT_BAR_COPY_ONE_LINE: &str = "qa.edit-bar.copy-one-line";
pub(crate) const EDIT_BAR_QUOTE: &str = "qa.edit-bar.quote";
pub(crate) const EDIT_BAR_PASTE: &str = "qa.edit-bar.paste";
pub(crate) const EDIT_BAR_PASTE_IMAGE: &str = "qa.edit-bar.paste-image";
pub(crate) const EDIT_BAR_CANCEL: &str = "qa.edit-bar.cancel";
pub(crate) const MENU_FIND: &str = "qa.menu.find";
pub(crate) const MENU_COMMAND_PALETTE: &str = "qa.menu.command-palette";
pub(crate) const MENU_RECONNECT: &str = "qa.menu.reconnect";
pub(crate) const MENU_CLOSE_TAB: &str = "qa.menu.close-tab";
pub(crate) const MENU_DETACH: &str = "qa.menu.detach";
pub(crate) const MENU_NEW_TAB: &str = "qa.menu.new-tab";
pub(crate) const MENU_SPLIT: &str = "qa.menu.split";
pub(crate) const MENU_PANE_1: &str = "qa.menu.pane-1";
pub(crate) const MENU_PANE_2: &str = "qa.menu.pane-2";
pub(crate) const MENU_SPLIT_DIRECTION: &str = "qa.menu.split-direction";
/// N panes: the menu's rows for panes 3 to 6 (later panes are reached by
/// Next pane, unmarked), and its pane commands.
pub(crate) const MENU_PANE_3: &str = "qa.menu.pane-3";
pub(crate) const MENU_PANE_4: &str = "qa.menu.pane-4";
pub(crate) const MENU_PANE_5: &str = "qa.menu.pane-5";
pub(crate) const MENU_PANE_6: &str = "qa.menu.pane-6";
pub(crate) const MENU_SPLIT_DOWN: &str = "qa.menu.split-down";
pub(crate) const MENU_NEXT_PANE: &str = "qa.menu.next-pane";
pub(crate) const MENU_ZOOM_PANE: &str = "qa.menu.zoom-pane";
pub(crate) const MENU_CLOSE_PANE: &str = "qa.menu.close-pane";
pub(crate) const MENU_RESIZE_PANES: &str = "qa.menu.resize-panes";
/// The pane map sheet: the menu's row, Done, and a peek's Open as tab.
pub(crate) const MENU_PANE_MAP: &str = "qa.menu.pane-map";
pub(crate) const PANE_MAP_CLOSE: &str = "qa.pane-map.close";
pub(crate) const PANE_MAP_OPEN_TAB: &str = "qa.pane-map.open-tab";
/// The size of a tab that is open on the computer too: the menu's rows and
/// the button over the terminal.
pub(crate) const MENU_FIT_TAB: &str = "qa.menu.fit-tab";
pub(crate) const MENU_KEEP_SIZE: &str = "qa.menu.keep-size";
pub(crate) const FIT_TAB: &str = "qa.terminal.fit-tab";
/// N panes: the compact pager's dots for panes 3 to 6.
pub(crate) const PAGER_PANE_3: &str = "qa.pager.pane.3";
pub(crate) const PAGER_PANE_4: &str = "qa.pager.pane.4";
pub(crate) const PAGER_PANE_5: &str = "qa.pager.pane.5";
pub(crate) const PAGER_PANE_6: &str = "qa.pager.pane.6";
/// Close Pane's confirmation (shell/pane_controls.rs).
pub(crate) const PANE_CLOSE_CONFIRM: &str = "qa.pane.close.confirm";
pub(crate) const PANE_CLOSE_CANCEL: &str = "qa.pane.close.cancel";
/// Resize mode's bar (shell/pane_controls.rs).
pub(crate) const RESIZE_LEFT: &str = "qa.resize.left";
pub(crate) const RESIZE_RIGHT: &str = "qa.resize.right";
pub(crate) const RESIZE_UP: &str = "qa.resize.up";
pub(crate) const RESIZE_DOWN: &str = "qa.resize.down";
pub(crate) const RESIZE_DONE: &str = "qa.resize.done";
/// The in-app key band's ctrl key (shell/key_band, #229): the band has no
/// accessibility elements of its own.
pub(crate) const KEY_BAND_CTRL: &str = "qa.keyband.ctrl";
/// Enter at the end of the status bar while the keyboard is down
/// (shell/key_band/quick.rs, issue 1168).
pub(crate) const STATUS_KEY_ENTER: &str = "qa.status.key-enter";
/// The QA band's input controls (terminal_controls.rs, `YEBISU_INPUT_QA`).
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(dead_code, reason = "the QA band is built only in a Simulator build")
)]
pub(crate) const BAND_MARK: &str = "qa.band.mark";
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(dead_code, reason = "the QA band is built only in a Simulator build")
)]
pub(crate) const BAND_COMMIT: &str = "qa.band.commit";
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(dead_code, reason = "the QA band is built only in a Simulator build")
)]
pub(crate) const BAND_DELETE: &str = "qa.band.delete";
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(dead_code, reason = "the QA band is built only in a Simulator build")
)]
pub(crate) const BAND_CANCEL: &str = "qa.band.cancel";
/// The QA band's image controls (handoff_qa.rs, `YEBISU_HANDOFF_QA`).
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(dead_code, reason = "the QA band is built only in a Simulator build")
)]
pub(crate) const BAND_IMAGE: &str = "qa.band.image";
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(dead_code, reason = "the QA band is built only in a Simulator build")
)]
pub(crate) const BAND_IMAGE_ONLY: &str = "qa.band.image-only";
/// The status bar's Reconnect chip (shell/status_bar.rs), shown while
/// disconnected.
pub(crate) const STATUS_RECONNECT: &str = "qa.status.reconnect";
/// The sidebar footer's Hosts and Settings (shell/footer.rs) and the rail's
/// (shell/rail/view.rs), which open the same sheets when the sidebar is a rail.
pub(crate) const FOOTER_HOSTS: &str = "qa.footer.hosts";
pub(crate) const RAIL_HOSTS: &str = "qa.rail.hosts";
pub(crate) const FOOTER_SETTINGS: &str = "qa.footer.settings";
pub(crate) const RAIL_SETTINGS: &str = "qa.rail.settings";
/// The rail's Expand sidebar button and the sidebar's Collapse button, so a
/// test can choose the sidebar's width without a keyboard (SmokeQA+Panes).
pub(crate) const RAIL_EXPAND: &str = "qa.rail.expand";
pub(crate) const SIDEBAR_COLLAPSE: &str = "qa.sidebar.collapse";
/// The settings sheet's Close (settings_sheet/view.rs).
pub(crate) const SETTINGS_CLOSE: &str = "qa.settings.close";
/// The settings sheet's section buttons, one per `Section`
/// (settings_pages/sections.rs), in canvas order.
pub(crate) const SETTINGS_PAGE_DISPLAY: &str = "qa.settings.page.display";
pub(crate) const SETTINGS_PAGE_THEME: &str = "qa.settings.page.theme";
pub(crate) const SETTINGS_PAGE_INPUT: &str = "qa.settings.page.input";
pub(crate) const SETTINGS_PAGE_SHORTCUTS: &str = "qa.settings.page.shortcuts";
pub(crate) const SETTINGS_PAGE_KEY_BAR: &str = "qa.settings.page.key-bar";
/// Settings › Key bar: Add key… and the key editor.
pub(crate) const SETTINGS_KEY_BAR_ADD: &str = "qa.settings.key-bar.add";
pub(crate) const SETTINGS_KEY_BAR_LABEL: &str = "qa.settings.key-bar.label";
pub(crate) const SETTINGS_KEY_BAR_TEXT: &str = "qa.settings.key-bar.text";
pub(crate) const SETTINGS_KEY_BAR_SAVE: &str = "qa.settings.key-bar.save";
pub(crate) const SETTINGS_PAGE_CONNECTION: &str = "qa.settings.page.connection";
pub(crate) const SETTINGS_PAGE_NOTIFICATIONS: &str = "qa.settings.page.notifications";
pub(crate) const SETTINGS_PAGE_HOSTS_AND_KEYS: &str = "qa.settings.page.hosts-and-keys";
pub(crate) const SETTINGS_PAGE_ABOUT: &str = "qa.settings.page.about";
/// About's Send feedback row and that page's controls
/// (settings_sheet/view/feedback.rs).
pub(crate) const SETTINGS_FEEDBACK_ROW: &str = "qa.settings.feedback.row";
pub(crate) const SETTINGS_FEEDBACK_FIELD: &str = "qa.settings.feedback.field";
pub(crate) const SETTINGS_FEEDBACK_LEAVE_OUT: &str = "qa.settings.feedback.leave-out-details";
pub(crate) const SETTINGS_FEEDBACK_OPEN: &str = "qa.settings.feedback.open";
pub(crate) const SETTINGS_FEEDBACK_COPY: &str = "qa.settings.feedback.copy";
/// The Display page's density buttons (settings_sheet/view.rs,
/// `settings_fonts`).
pub(crate) const SETTINGS_DENSITY_REGULAR: &str = "qa.settings.density.regular";
pub(crate) const SETTINGS_DENSITY_COMPACT: &str = "qa.settings.density.compact";
/// The Display page's app zoom buttons (settings_sheet/view/zoom.rs).
pub(crate) const SETTINGS_ZOOM_SMALLER: &str = "qa.settings.zoom.smaller";
pub(crate) const SETTINGS_ZOOM_RESET: &str = "qa.settings.zoom.reset";
pub(crate) const SETTINGS_ZOOM_LARGER: &str = "qa.settings.zoom.larger";
/// The "Window too small" screen's zoom reset (shell/fit.rs).
pub(crate) const TOO_SMALL_ZOOM_RESET: &str = "qa.too-small.zoom-reset";
/// The terminal's input area (terminal_view.rs, `terminal-input`): a tap
/// there gives the terminal the keyboard.
pub(crate) const TERMINAL_INPUT: &str = "qa.terminal.input";
/// Reconnect in the empty terminal area (terminal_view/empty_state.rs).
pub(crate) const TERMINAL_EMPTY_RECONNECT: &str = "qa.terminal.empty-reconnect";
/// A pane's Jump to bottom button (terminal_jump.rs), shown while it
/// shows its scrollback (issue #137 PR 5).
pub(crate) const TERMINAL_JUMP_BOTTOM: &str = "qa.terminal.jump_bottom";
/// SH1-152's QA controls (edit_menu_qa_sh1_152.rs, `YEBISU_SH1_152_CASE`),
/// one per command; Begin keeps its identifier when it reads "Begun". The
/// second E5 scene's controls ("152 Two ...") have their own identifiers.
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(
        dead_code,
        reason = "the SH1-152 controls are built only in a Simulator build"
    )
)]
pub(crate) const SH1_152_BEGIN: &str = "qa.sh1-152.begin";
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(
        dead_code,
        reason = "the SH1-152 controls are built only in a Simulator build"
    )
)]
pub(crate) const SH1_152_SELECT: &str = "qa.sh1-152.select";
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(
        dead_code,
        reason = "the SH1-152 controls are built only in a Simulator build"
    )
)]
pub(crate) const SH1_152_MUTATE: &str = "qa.sh1-152.mutate";
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(
        dead_code,
        reason = "the SH1-152 controls are built only in a Simulator build"
    )
)]
pub(crate) const SH1_152_REPLAY: &str = "qa.sh1-152.replay";
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(
        dead_code,
        reason = "the SH1-152 controls are built only in a Simulator build"
    )
)]
pub(crate) const SH1_152_FRESH: &str = "qa.sh1-152.fresh";
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(
        dead_code,
        reason = "the SH1-152 controls are built only in a Simulator build"
    )
)]
pub(crate) const SH1_152_END: &str = "qa.sh1-152.end";
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(
        dead_code,
        reason = "the SH1-152 controls are built only in a Simulator build"
    )
)]
pub(crate) const SH1_152_ORDINARY: &str = "qa.sh1-152.ordinary";
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(
        dead_code,
        reason = "the SH1-152 controls are built only in a Simulator build"
    )
)]
pub(crate) const SH1_152_RESTORE: &str = "qa.sh1-152.restore";
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(
        dead_code,
        reason = "the SH1-152 controls are built only in a Simulator build"
    )
)]
pub(crate) const SH1_152_SECOND: &str = "qa.sh1-152.second";
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(
        dead_code,
        reason = "the SH1-152 controls are built only in a Simulator build"
    )
)]
pub(crate) const SH1_152_TWO_BEGIN: &str = "qa.sh1-152.two.begin";
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(
        dead_code,
        reason = "the SH1-152 controls are built only in a Simulator build"
    )
)]
pub(crate) const SH1_152_TWO_SELECT: &str = "qa.sh1-152.two.select";
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(
        dead_code,
        reason = "the SH1-152 controls are built only in a Simulator build"
    )
)]
pub(crate) const SH1_152_TWO_END: &str = "qa.sh1-152.two.end";
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(
        dead_code,
        reason = "the SH1-152 controls are built only in a Simulator build"
    )
)]
pub(crate) const SH1_152_TWO_CLOSE: &str = "qa.sh1-152.two.close";
/// An empty space at the end of SH1-152's strip: no handler, and it stops
/// the touch, so a tap there changes nothing in the app. EditMenuQA presses
/// it after every launch until GPUI counts a press (`touchReady`, as P12
/// does with `P12_EMPTY`): the first touch after a launch can reach nothing.
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(
        dead_code,
        reason = "the SH1-152 controls are built only in a Simulator build"
    )
)]
pub(crate) const SH1_152_EMPTY: &str = "qa.sh1-152.empty";
/// SH1-153's controls (edit_menu_qa.rs, `YEBISU_EDIT_MENU_QA`).
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(dead_code, reason = "the QA strip is built only in a Simulator build")
)]
pub(crate) const EDIT_PREPARE: &str = "qa.edit.prepare";
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(dead_code, reason = "the QA strip is built only in a Simulator build")
)]
pub(crate) const EDIT_SELECT: &str = "qa.edit.select";
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(dead_code, reason = "the QA strip is built only in a Simulator build")
)]
pub(crate) const EDIT_EXECUTE: &str = "qa.edit.execute";
/// P8's "Native next" (native_edit_qa.rs, `YEBISU_NATIVE_QA`).
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(dead_code, reason = "the QA strip is built only in a Simulator build")
)]
pub(crate) const NATIVE_NEXT: &str = "qa.native.next";
/// SH1-156's "Discard composition" (sh1_156_qa.rs, `YEBISU_SH1_156_QA`).
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(dead_code, reason = "the QA strip is built only in a Simulator build")
)]
pub(crate) const SH1_156_DISCARD: &str = "qa.sh1-156.discard";
/// The Input page's "Start a selection" and "Copy" choices
/// (settings_sheet/view.rs, `settings_choices`; labels from
/// settings_pages/choices.rs), which SH1-151 sets.
pub(crate) const SETTINGS_START_DOUBLE_TAP: &str = "qa.settings.start-selection.double-tap";
pub(crate) const SETTINGS_START_DRAG: &str = "qa.settings.start-selection.drag";
pub(crate) const SETTINGS_COPY_MANUAL: &str = "qa.settings.copy.manual";
pub(crate) const SETTINGS_COPY_ON_SELECTION: &str = "qa.settings.copy.on-selection";
pub(crate) const SETTINGS_CONTROL_V_PASTE: &str = "qa.settings.control-v.paste";
pub(crate) const SETTINGS_CONTROL_V_PROGRAM: &str = "qa.settings.control-v.program";
/// The Display page's Pictures in Herdr 2 terminals.
pub(crate) const SETTINGS_PICTURES_OFF: &str = "qa.settings.pictures.off";
pub(crate) const SETTINGS_PICTURES_ON: &str = "qa.settings.pictures.on";
/// P12's fixture controls (native_menus_qa.rs, `YEBISU_P12_QA`), one per
/// setup step, in the order the panel draws them (UI test redesign S5).
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(
        dead_code,
        reason = "the P12 fixture panel is built only in a Simulator build"
    )
)]
pub(crate) const P12_REMOTE: &str = "qa.p12.remote";
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(
        dead_code,
        reason = "the P12 fixture panel is built only in a Simulator build"
    )
)]
pub(crate) const P12_REARM: &str = "qa.p12.rearm";
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(
        dead_code,
        reason = "the P12 fixture panel is built only in a Simulator build"
    )
)]
pub(crate) const P12_SIDEBAR: &str = "qa.p12.sidebar";
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(
        dead_code,
        reason = "the P12 fixture panel is built only in a Simulator build"
    )
)]
pub(crate) const P12_PALETTE: &str = "qa.p12.palette";
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(
        dead_code,
        reason = "the P12 fixture panel is built only in a Simulator build"
    )
)]
pub(crate) const P12_RELEASE: &str = "qa.p12.release";
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(
        dead_code,
        reason = "the P12 fixture panel is built only in a Simulator build"
    )
)]
pub(crate) const P12_HOST: &str = "qa.p12.host";
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(
        dead_code,
        reason = "the P12 fixture panel is built only in a Simulator build"
    )
)]
pub(crate) const P12_PANE: &str = "qa.p12.pane";
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(
        dead_code,
        reason = "the P12 fixture panel is built only in a Simulator build"
    )
)]
pub(crate) const P12_BOOT: &str = "qa.p12.boot";
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(
        dead_code,
        reason = "the P12 fixture panel is built only in a Simulator build"
    )
)]
pub(crate) const P12_FOCUS: &str = "qa.p12.focus";
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(
        dead_code,
        reason = "the P12 fixture panel is built only in a Simulator build"
    )
)]
pub(crate) const P12_CURRENT: &str = "qa.p12.current";
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(
        dead_code,
        reason = "the P12 fixture panel is built only in a Simulator build"
    )
)]
pub(crate) const P12_CAPABILITY: &str = "qa.p12.capability";
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(
        dead_code,
        reason = "the P12 fixture panel is built only in a Simulator build"
    )
)]
pub(crate) const P12_RESET: &str = "qa.p12.reset";
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(
        dead_code,
        reason = "the P12 fixture panel is built only in a Simulator build"
    )
)]
pub(crate) const P12_FINISH: &str = "qa.p12.finish";
/// The modal fixture panel's controls (`YEBISU_P12_QA=modal`): open and close
/// Settings, open and close Find, each over the real OS menu.
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(
        dead_code,
        reason = "the P12 fixture panel is built only in a Simulator build"
    )
)]
pub(crate) const P12_MODAL_SETTINGS: &str = "qa.p12.modal-settings";
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(
        dead_code,
        reason = "the P12 fixture panel is built only in a Simulator build"
    )
)]
pub(crate) const P12_MODAL_SETTINGS_AFTER: &str = "qa.p12.modal-settings-after";
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(
        dead_code,
        reason = "the P12 fixture panel is built only in a Simulator build"
    )
)]
pub(crate) const P12_MODAL_FIND: &str = "qa.p12.modal-find";
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(
        dead_code,
        reason = "the P12 fixture panel is built only in a Simulator build"
    )
)]
pub(crate) const P12_MODAL_FIND_AFTER: &str = "qa.p12.modal-find-after";
/// An empty strip at the foot of P12's fixture panel: no handler, and the
/// panel stops the touch, so a tap there changes nothing in the app. P12
/// taps it to close an open OS menu (it replaced a fixed window point).
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(
        dead_code,
        reason = "the P12 fixture panel is built only in a Simulator build"
    )
)]
pub(crate) const P12_EMPTY: &str = "qa.p12.empty";
/// The Display page's font size buttons (settings_sheet/view.rs,
/// `settings_fonts`), which P11 presses (UI test redesign S6).
pub(crate) const SETTINGS_FONT_SMALLER: &str = "qa.settings.font.smaller";
pub(crate) const SETTINGS_FONT_LARGER: &str = "qa.settings.font.larger";
/// The Theme page's local palette choices (p15_settings_view.rs), one per
/// `theme_picker::SUPPORTED` palette, which P15 presses.
pub(crate) const SETTINGS_THEME_OWNER_DEFAULT: &str = "qa.settings.theme.owner-default";
pub(crate) const SETTINGS_THEME_HIGH_CONTRAST: &str = "qa.settings.theme.high-contrast";
/// The third choice, a host's Ghostty colours, and the row that reads them
/// (theme_picker/ghostty/view.rs).
pub(crate) const SETTINGS_THEME_GHOSTTY: &str = "qa.settings.theme.ghostty";
pub(crate) const SETTINGS_THEME_GHOSTTY_READ: &str = "qa.settings.theme.ghostty-read";
/// P11's "Probe modal callbacks" (settings_sheet/qa.rs, `YEBISU_P11_QA`
/// without the `test-support` feature).
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim", not(feature = "test-support"))),
    allow(dead_code, reason = "the P11 probe is built only in a Simulator build")
)]
pub(crate) const P11_PROBE: &str = "qa.p11.probe";
/// P11's "Observer next" (settings_sheet/observer_qa.rs, `YEBISU_P11_QA`
/// with the `test-support` feature); it keeps its identifier when it reads
/// "Observer matrix collected" or "Observer failed".
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim", feature = "test-support")),
    allow(
        dead_code,
        reason = "the P11 observer is built only in a test-support Simulator build"
    )
)]
pub(crate) const P11_OBSERVER: &str = "qa.p11.observer";
/// P14's "P14 next" (notification_view/qa.rs, `YEBISU_P14_QA`).
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim")),
    allow(
        dead_code,
        reason = "the P14 control is built only in a Simulator build"
    )
)]
pub(crate) const P14_NEXT: &str = "qa.p14.next";
/// The notification toast (notification_view.rs, `render_notification`);
/// a tap on it opens the notification's target.
pub(crate) const NOTIFICATION_TOAST: &str = "qa.notification.toast";
/// The sidebar's host list (shell/sidebar/view.rs, `sidebar-list`), a list
/// that scrolls, and the host rows P15's fixture hosts draw in it (P15
/// presses `qa-beta` to switch hosts). Other hosts have no identifier.
pub(crate) const SIDEBAR_LIST: &str = "qa.sidebar.list";
pub(crate) const SIDEBAR_HOST_QA_ALPHA: &str = "qa.sidebar.host.qa-alpha";
pub(crate) const SIDEBAR_HOST_QA_BETA: &str = "qa.sidebar.host.qa-beta";
/// The sidebar magnifier (shell/filter.rs, `sidebar-search`): it opens the
/// native search panel.
pub(crate) const SIDEBAR_SEARCH: &str = "qa.sidebar.search";
/// The "Clear filter" button of the sidebar's "Filtered by" row
/// (shell/filter.rs, `filter-clear`).
pub(crate) const SIDEBAR_FILTER_CLEAR: &str = "qa.sidebar.filter-clear";
/// Rename in place (issue #143). The field, its clear overlay and its hint
/// are herdr-uikit's UIKit views: yebisu passes these identifiers in
/// `NativeInlineFieldIdentifiers` (shell/rename/native.rs) instead of
/// `qa_ax::mark` (scripts/ios/qa-ax-ids-check.py, NATIVE).
#[cfg_attr(
    not(target_os = "ios"),
    allow(dead_code, reason = "only the iOS SDK adapter names them")
)]
pub(crate) const RENAME_FIELD: &str = "qa.rename.field";
#[cfg_attr(
    not(target_os = "ios"),
    allow(dead_code, reason = "only the iOS SDK adapter names them")
)]
pub(crate) const RENAME_OVERLAY: &str = "qa.rename.overlay";
#[cfg_attr(
    not(target_os = "ios"),
    allow(dead_code, reason = "only the iOS SDK adapter names them")
)]
pub(crate) const RENAME_HINT: &str = "qa.rename.hint";
/// The Rename items of the long-press menus: a space row's
/// (shell/sidebar/long_press.rs), an agent row's, the rail's
/// (shell/rail/menu.rs) and a tab's (shell/tab_row/menu.rs), with the
/// tab menu's Close Tab.
pub(crate) const SIDEBAR_SPACE_RENAME: &str = "qa.sidebar.space-rename";
/// A space row's menu's Close Space and its confirmation's two buttons
/// (#231, shell/space_close.rs).
pub(crate) const SIDEBAR_SPACE_CLOSE: &str = "qa.sidebar.space-close";
pub(crate) const SIDEBAR_SPACE_CLOSE_CONFIRM: &str = "qa.sidebar.space-close-confirm";
pub(crate) const SIDEBAR_SPACE_CLOSE_CANCEL: &str = "qa.sidebar.space-close-cancel";
/// A space row's menu's Changes (shell/changes.rs) and the view's Close.
pub(crate) const SIDEBAR_SPACE_CHANGES: &str = "qa.sidebar.space-changes";
pub(crate) const CHANGES_CLOSE: &str = "qa.changes.close";
/// The bar over chosen lines of a difference (shell/changes/select_view.rs).
pub(crate) const CHANGES_COPY: &str = "qa.changes.copy";
pub(crate) const CHANGES_DESELECT: &str = "qa.changes.deselect";
/// Delete Host (#250, shell/hosts_sheet/delete_view.rs): the saved-host
/// fixture's Hosts row (a left swipe on it shows its Delete), that Delete,
/// the Edit sheet's Delete Host, and the confirmation's two buttons.
pub(crate) const HOSTS_ROW_QA_ALPHA: &str = "qa.hosts.row.qa-alpha";
pub(crate) const HOSTS_DELETE_QA_ALPHA: &str = "qa.hosts.delete.qa-alpha";
pub(crate) const HOSTS_EDIT_DELETE: &str = "qa.hosts.edit-delete";
pub(crate) const HOSTS_DELETE_CONFIRM: &str = "qa.hosts.delete-confirm";
pub(crate) const HOSTS_DELETE_CANCEL: &str = "qa.hosts.delete-cancel";
/// The Hosts sheet's Add host and the Add host sheet's two text fields
/// (shell/hosts_sheet/view.rs, name_field.rs).
pub(crate) const HOSTS_ADD: &str = "qa.hosts.add";
/// The demo herd (shell/demo.rs): Try the demo in the Add host sheet, and
/// Leave demo in the Hosts sheet's row of a running demo.
pub(crate) const DEMO_TRY: &str = "qa.demo.try";
pub(crate) const DEMO_LEAVE: &str = "qa.demo.leave";
pub(crate) const HOSTS_HOST_FIELD: &str = "qa.hosts.host-field";
pub(crate) const HOSTS_NAME_FIELD: &str = "qa.hosts.name-field";
/// SSH options in the Add host and Edit host sheets (U1, plan 3.9): the
/// field (shell/hosts_sheet/options_field.rs), its live summary labelled
/// with the summary text, and "I compared this fingerprint…"
/// (options_view.rs); one row per jump line in route order, labelled with
/// the line (jump_lines_view.rs).
pub(crate) const HOSTS_OPTIONS_FIELD: &str = "qa.hosts.options-field";
pub(crate) const HOSTS_OPTIONS_SUMMARY: &str = "qa.hosts.options-summary";
pub(crate) const HOSTS_COMPARED: &str = "qa.hosts.compared";
pub(crate) const HOSTS_JUMP_LINE_0: &str = "qa.hosts.jump-line.0";
pub(crate) const HOSTS_JUMP_LINE_1: &str = "qa.hosts.jump-line.1";
pub(crate) const HOSTS_JUMP_LINE_2: &str = "qa.hosts.jump-line.2";
pub(crate) const HOSTS_JUMP_LINE_3: &str = "qa.hosts.jump-line.3";
/// The Edit host sheet's Herdr 2 transport (E2b,
/// shell/hosts_sheet/options_et.rs): SSH, ET, the ET destination field, its
/// limit (Tailscale only, No limit) and Save transport. The block shows only
/// in a build with an ET client; the limit only while ET is chosen.
pub(crate) const HOSTS_ET_SSH: &str = "qa.hosts.et-ssh";
pub(crate) const HOSTS_ET_ET: &str = "qa.hosts.et-et";
pub(crate) const HOSTS_ET_DESTINATION: &str = "qa.hosts.et-destination";
pub(crate) const HOSTS_ET_LIMIT_TAILSCALE: &str = "qa.hosts.et-limit-tailscale";
pub(crate) const HOSTS_ET_LIMIT_ANY: &str = "qa.hosts.et-limit-any";
pub(crate) const HOSTS_ET_SAVE: &str = "qa.hosts.et-save";
/// Scan and Trust key (shell/hosts_sheet/view.rs), and the Edit button of
/// the saved host jump-check.py names `forward-qa`, which L5 (e) presses.
pub(crate) const HOSTS_SCAN: &str = "qa.hosts.scan";
pub(crate) const HOSTS_TRUST: &str = "qa.hosts.trust";
pub(crate) const HOSTS_EDIT_FORWARD_QA: &str = "qa.hosts.edit.forward-qa";
pub(crate) const SIDEBAR_AGENT_RENAME: &str = "qa.sidebar.agent-rename";
/// An AGENTS row menu's Open and Pin/Unpin (SH1-347,
/// shell/sidebar/agent_menu.rs), the Herdr 2 mock's agent row (t2 under
/// YEBISU_CORE_QA) and the AGENTS heading, which the agent-menu QA presses
/// to dismiss a menu.
pub(crate) const SIDEBAR_AGENT_OPEN: &str = "qa.sidebar.agent-open";
pub(crate) const SIDEBAR_AGENT_PIN: &str = "qa.sidebar.agent-pin";
/// Its Mark Read or Mark Unread, and Send Esc.
pub(crate) const SIDEBAR_AGENT_READ: &str = "qa.sidebar.agent-read";
pub(crate) const SIDEBAR_AGENT_ESC: &str = "qa.sidebar.agent-esc";
pub(crate) const SIDEBAR_CORE_AGENT: &str = "qa.sidebar.core-agent";
pub(crate) const SIDEBAR_AGENTS_HEADING: &str = "qa.sidebar.agents-heading";
/// The Hosts / Inbox switch above the sidebar's list (shell/inbox/view.rs).
pub(crate) const SIDEBAR_VIEW_HOSTS: &str = "qa.sidebar.view-hosts";
pub(crate) const SIDEBAR_VIEW_INBOX: &str = "qa.sidebar.view-inbox";
/// The newest banner of the Inbox (shell/inbox/banner.rs).
pub(crate) const INBOX_BANNER: &str = "qa.inbox.banner";
/// The rail's Inbox button (shell/rail/view.rs).
pub(crate) const RAIL_INBOX: &str = "qa.rail.inbox";
pub(crate) const RAIL_MENU_RENAME: &str = "qa.rail.menu-rename";
pub(crate) const TAB_MENU_RENAME: &str = "qa.tab.menu-rename";
pub(crate) const TAB_MENU_CLOSE: &str = "qa.tab.menu-close";
/// The question before a tab or a terminal closes (`shell/close_ask.rs`).
pub(crate) const CLOSE_ASK_CONFIRM: &str = "qa.close.confirm";
pub(crate) const CLOSE_ASK_CANCEL: &str = "qa.close.cancel";
pub(crate) const SIDEBAR_AGENT_CLOSE: &str = "qa.sidebar.agent-close";
pub(crate) const SIDEBAR_SPACE_TERMINALS: &str = "qa.sidebar.space-terminals";
/// The current space's name in its sidebar row and the current tab's label,
/// where the rename QA (SmokeQA+Rename.swift) long-presses and double-taps.
pub(crate) const SIDEBAR_CURRENT_SPACE: &str = "qa.sidebar.current-space";
pub(crate) const TABS_CURRENT: &str = "qa.tabs.current";
/// The Herdr 1 agent row of the focused pane and the rail's current space,
/// which the rename QA long-presses (S7, S8).
pub(crate) const SIDEBAR_CURRENT_AGENT: &str = "qa.sidebar.current-agent";
pub(crate) const RAIL_CURRENT_SPACE: &str = "qa.rail.current-space";
/// The host row of the saved host named `forward-qa` (scripts/ios/forward-check.py).
pub(crate) const SIDEBAR_HOST_FORWARD_QA: &str = "qa.sidebar.host.forward-qa";
/// The forward sheet (issue 140, shell/forward_sheet/view.rs): its Remote
/// port field, Forward, Close, and the first of the host's listening-port
/// chips. Identifiers are constants, so one names the first chip rather
/// than a port.
pub(crate) const FORWARD_FIELD: &str = "qa.forward.field";
pub(crate) const FORWARD_SUBMIT: &str = "qa.forward.submit";
pub(crate) const FORWARD_CLOSE: &str = "qa.forward.close";
pub(crate) const FORWARD_CHIP: &str = "qa.forward.chip";
/// The compose sheet (shell/compose_sheet/view.rs) and the button in the
/// status bar that opens it.
pub(crate) const COMPOSE_OPEN: &str = "qa.compose.open";
pub(crate) const COMPOSE_FIELD: &str = "qa.compose.field";
pub(crate) const COMPOSE_PHOTO: &str = "qa.compose.photo";
pub(crate) const COMPOSE_SCREENSHOT: &str = "qa.compose.screenshot";
pub(crate) const COMPOSE_DICTATE: &str = "qa.compose.dictate";
pub(crate) const COMPOSE_LANGUAGE: &str = "qa.compose.language";
pub(crate) const COMPOSE_PASTE: &str = "qa.compose.paste";
pub(crate) const COMPOSE_REMOVE: &str = "qa.compose.remove";
pub(crate) const COMPOSE_RETURN: &str = "qa.compose.return";
pub(crate) const COMPOSE_SEND: &str = "qa.compose.send";
pub(crate) const COMPOSE_CLOSE: &str = "qa.compose.close";
pub(crate) const COMPOSE_DISCARD: &str = "qa.compose.discard";
/// The sidebar's first forward row (shell/sidebar/forward_row.rs): a tap
/// opens a listening forward's page in Safari.
pub(crate) const FORWARD_ROW: &str = "qa.forward.row";
/// Forward port… in a host row's long-press menu (shell/sidebar/long_press.rs).
pub(crate) const HOST_MENU_FORWARD: &str = "qa.host-menu.forward";
/// The touch-and-hold link card (terminal_links/menu.rs, option B): the card
/// itself and its Open in Browser, Copy Link or Copy Path, Copy/Paste… and
/// Cancel buttons.
pub(crate) const URL_CARD: &str = "qa.url-card";
pub(crate) const URL_CARD_OPEN: &str = "qa.url-card.open";
/// Show File on the card.
pub(crate) const URL_CARD_FILE: &str = "qa.url-card.file";
pub(crate) const URL_CARD_GO: &str = "qa.url-card.go";
pub(crate) const URL_CARD_COPY: &str = "qa.url-card.copy";
pub(crate) const URL_CARD_COPY_PASTE: &str = "qa.url-card.copy-paste";
pub(crate) const URL_CARD_CANCEL: &str = "qa.url-card.cancel";

#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim", feature = "test-support")),
    allow(dead_code)
)]
pub(crate) const OFFLINE_DOC_SPACE_FIRST: &str = "qa.sidebar.offline-doc-first";
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim", feature = "test-support")),
    allow(dead_code)
)]
pub(crate) const OFFLINE_DOC_SPACE_SECOND: &str = "qa.sidebar.offline-doc-second";
/// The files sheet (shell/files_sheet/view.rs).
pub(crate) const FILES_BACK: &str = "qa.files.back";
pub(crate) const FILES_CLOSE: &str = "qa.files.close";
pub(crate) const FILES_COPY: &str = "qa.files.copy";
pub(crate) const FILES_FORMATTED: &str = "qa.files.formatted";
pub(crate) const FILES_REFRESH: &str = "qa.files.refresh";
pub(crate) const FILES_SOURCE: &str = "qa.files.source";
/// Settings host-file entry controls.
pub(crate) const SETTINGS_HOST_FILE_PATH: &str = "qa.settings.host-file.path";
pub(crate) const SETTINGS_HOST_FILE_APPROVAL: &str = "qa.settings.host-file.approval";
pub(crate) const SETTINGS_HOST_FILE_SAVE: &str = "qa.settings.host-file.save";
pub(crate) const SETTINGS_HOST_FILE_READ: &str = "qa.settings.host-file.read-again";
pub(crate) const SETTINGS_HOST_FILE_STATE: &str = "qa.settings.host-file.state";

/// Entry fixture's synthetic saved-host rows.
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim", feature = "test-support")),
    allow(dead_code, reason = "entry fixture only")
)]
pub(crate) const SIDEBAR_HOST_ENTRY_ALPHA: &str = "qa.sidebar.host.entry-alpha";
#[cfg_attr(
    not(all(target_os = "ios", target_abi = "sim", feature = "test-support")),
    allow(dead_code, reason = "entry fixture only")
)]
pub(crate) const SIDEBAR_HOST_ENTRY_BETA: &str = "qa.sidebar.host.entry-beta";
