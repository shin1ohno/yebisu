//! The tab row's … menu. Herdr 2 puts tab and split commands first, then
//! clipboard and connection actions (Herdr2.dc.html:123–132). A row keeps its
//! place: a new one comes after the group it belongs to, and one that comes
//! and goes stands at the end, so that it moves no other under the finger.
use super::{
    ChromeState, HerdrKind,
    herdr2_frame::panes,
    other_pane::ONLY_THERE,
    style::{color, metric, radius, shadow, text},
};
use crate::shell::menu_hover::MenuHover as _;
use crate::shell::text_size::TextPoints as _;
use crate::{actions, app::Smoke, core::herdr_doc_blocks::OtherPane};
use gpui::{AnyElement, Context, MouseButton, Window, div, prelude::*, px, rgb};
use sheprd_commands::Command;

// Herdr2.dc.html:123. The menu is inset from the column and clears the tab row.
const MENU_RIGHT: f32 = metric::SMALL_INSET;
const MENU_TOP: f32 = 40.;
const DETACH_LABEL: &str = "Detach (keeps terminals running)";
const COMMAND_UNAVAILABLE: &str = "Action unavailable";
const HERDR2_TAB_COMMANDS: [(OverflowItem, Command, &str, &str); 3] = [
    (OverflowItem::NewTab, Command::Tab, "New tab", "⌘T"),
    (
        OverflowItem::Split,
        Command::SplitRight,
        "Split right",
        "⌘D",
    ),
    (OverflowItem::Split, Command::SplitDown, "Split down", "⇧⌘D"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OverflowItem {
    /// The compose sheet: write a longer message, then send it as one paste.
    Compose,
    Paste,
    PasteImage,
    SelectText,
    Copy,
    /// The edit bar's Quote, which a narrow bar has no room for.
    Quote,
    Find,
    CommandPalette,
    Reconnect,
    CloseTab,
    Detach,
    NewTab,
    /// Herdr 2's band controls (L8): the band retires once these are here.
    Split,
    Pane1,
    Pane2,
    SplitDirection,
    /// N panes: every pane by Next pane, and the focused pane's Zoom, Close
    /// and Resize mode.
    NextPane,
    ZoomPane,
    ClosePane,
    ResizePanes,
    /// Every pane of the tab, live (`pane_map/sheet.rs`).
    PaneMap,
    /// The tab takes this iPad's size now.
    FitTab,
    /// Whether this host's tabs keep the computer's size until a key.
    KeepSize,
    /// A finger's swipe on the terminal: arrow keys, or scrolling again.
    SwipeArrows,
    /// Continue the agent a host restart ended; drawn only with an offer.
    Resume,
}

impl OverflowItem {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Compose => super::compose_sheet::LABEL,
            Self::Paste => "Paste",
            Self::PasteImage => "Paste image",
            Self::SelectText => "Select text",
            Self::Copy => "Copy",
            Self::Quote => super::edit_bar::EditBarItem::Quote.label(),
            Self::Find => "Find",
            Self::CommandPalette => "Command palette",
            Self::Reconnect => "Reconnect",
            Self::CloseTab => "Close tab",
            Self::Detach => panes::DETACH,
            Self::NewTab => "New tab",
            Self::Split => panes::SPLIT,
            Self::Pane1 => panes::PANE_1,
            Self::Pane2 => panes::PANE_2,
            Self::SplitDirection => panes::ORIENTATION,
            Self::NextPane => "Next pane",
            Self::ZoomPane => "Zoom pane",
            Self::ClosePane => "Close pane…",
            Self::ResizePanes => "Resize panes",
            Self::PaneMap => "Show all panes",
            Self::FitTab => "Fit to iPad",
            Self::KeepSize => "Keep the computer's size",
            Self::SwipeArrows => "Swipe for arrow keys",
            Self::Resume => "Resume agent",
        }
    }
}

impl OverflowItem {
    /// The item's QA accessibility mark (`qa_ax::mark`), labelled with the
    /// text it paints; `None` unless the QA layer is on.
    fn qa_mark(self, label: &'static str) -> Option<AnyElement> {
        use crate::qa_ax::ids;
        match self {
            Self::Compose => crate::qa_ax::mark(ids::MENU_COMPOSE, label),
            Self::Paste => crate::qa_ax::mark(ids::MENU_PASTE, label),
            Self::PasteImage => crate::qa_ax::mark(ids::MENU_PASTE_IMAGE, label),
            Self::SelectText => crate::qa_ax::mark(ids::MENU_SELECT_TEXT, label),
            Self::Copy => crate::qa_ax::mark(ids::MENU_COPY, label),
            Self::Quote => crate::qa_ax::mark(ids::MENU_QUOTE, label),
            Self::Find => crate::qa_ax::mark(ids::MENU_FIND, label),
            Self::CommandPalette => crate::qa_ax::mark(ids::MENU_COMMAND_PALETTE, label),
            Self::Reconnect => crate::qa_ax::mark(ids::MENU_RECONNECT, label),
            Self::CloseTab => crate::qa_ax::mark(ids::MENU_CLOSE_TAB, label),
            Self::Detach => crate::qa_ax::mark(ids::MENU_DETACH, label),
            Self::NewTab => crate::qa_ax::mark(ids::MENU_NEW_TAB, label),
            Self::Split => crate::qa_ax::mark(ids::MENU_SPLIT, label),
            Self::Pane1 => crate::qa_ax::mark(ids::MENU_PANE_1, label),
            Self::Pane2 => crate::qa_ax::mark(ids::MENU_PANE_2, label),
            Self::SplitDirection => crate::qa_ax::mark(ids::MENU_SPLIT_DIRECTION, label),
            Self::NextPane => crate::qa_ax::mark(ids::MENU_NEXT_PANE, label),
            Self::ZoomPane => crate::qa_ax::mark(ids::MENU_ZOOM_PANE, label),
            Self::ClosePane => crate::qa_ax::mark(ids::MENU_CLOSE_PANE, label),
            Self::ResizePanes => crate::qa_ax::mark(ids::MENU_RESIZE_PANES, label),
            Self::PaneMap => crate::qa_ax::mark(ids::MENU_PANE_MAP, label),
            Self::FitTab => crate::qa_ax::mark(ids::MENU_FIT_TAB, label),
            Self::KeepSize => crate::qa_ax::mark(ids::MENU_KEEP_SIZE, label),
            Self::SwipeArrows | Self::Resume => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OverflowEntry {
    pub(crate) item: OverflowItem,
    pub(crate) enabled: bool,
    pub(crate) reason: Option<&'static str>,
}

pub(crate) const NOT_CONNECTED: &str = "Not connected";
pub(crate) const ALREADY_CONNECTED: &str = "Already connected";
pub(crate) const STILL_CONNECTING: &str = "Still connecting";
pub(crate) const FIND_UNAVAILABLE: &str = "Find is not available for this terminal";

fn entry(item: OverflowItem, enabled: bool, reason: &'static str) -> OverflowEntry {
    OverflowEntry {
        item,
        enabled,
        reason: (!enabled).then_some(reason),
    }
}

/// The ... menu for Herdr 1 or Herdr 2 (plan v2 7.5).
pub(crate) fn overflow_menu_items(state: &ChromeState) -> Vec<OverflowEntry> {
    let online = state.connected;
    let paste = [
        entry(OverflowItem::Paste, online, NOT_CONNECTED),
        entry(OverflowItem::PasteImage, online, NOT_CONNECTED),
        entry(OverflowItem::Compose, online, NOT_CONNECTED),
    ];
    let reconnect = entry(
        OverflowItem::Reconnect,
        state.offers_reconnect(),
        if state.connecting {
            STILL_CONNECTING
        } else {
            ALREADY_CONNECTED
        },
    );
    let select = entry(OverflowItem::SelectText, online, NOT_CONNECTED);
    let find = entry(OverflowItem::Find, state.find_available, FIND_UNAVAILABLE);
    let mut items = Vec::new();
    match state.kind {
        HerdrKind::Herdr1 => {
            items.extend(paste);
            items.push(select);
            if state.selecting {
                items.push(entry(OverflowItem::Copy, true, NOT_CONNECTED));
            }
            items.extend([
                find,
                entry(OverflowItem::CommandPalette, true, NOT_CONNECTED),
                reconnect,
                entry(OverflowItem::CloseTab, online, NOT_CONNECTED),
            ]);
        }
        HerdrKind::Herdr2 => {
            items.extend([
                entry(OverflowItem::NewTab, online, NOT_CONNECTED),
                entry(OverflowItem::Split, online, NOT_CONNECTED),
            ]);
            items.extend(paste);
            items.extend([
                reconnect,
                entry(OverflowItem::CommandPalette, true, NOT_CONNECTED),
                entry(OverflowItem::Detach, online, NOT_CONNECTED),
            ]);
            // Preserve selection and the existing pane controls. The view
            // draws pane controls only when the active tab has two panes.
            items.extend([select, entry(OverflowItem::Copy, online, NOT_CONNECTED)]);
            if state.find_available {
                items.push(find);
            }
            for item in [
                OverflowItem::Pane1,
                OverflowItem::Pane2,
                OverflowItem::SplitDirection,
                OverflowItem::NextPane,
                OverflowItem::ZoomPane,
                OverflowItem::ClosePane,
                OverflowItem::ResizePanes,
            ] {
                items.push(entry(item, online, NOT_CONNECTED));
            }
        }
    }
    if state.quotes {
        items.push(entry(OverflowItem::Quote, true, NOT_CONNECTED));
    }
    items
}

fn menu_entries_for_frame(state: &ChromeState, compact: bool) -> Vec<OverflowEntry> {
    let mut items = overflow_menu_items(state);
    if compact && state.kind == HerdrKind::Herdr1 {
        // Compact has no separate new-tab button.
        items.insert(
            0,
            entry(OverflowItem::NewTab, state.connected, NOT_CONNECTED),
        );
    }
    if compact && state.kind == HerdrKind::Herdr2 {
        // Compact has no × on a tab either.
        items.push(entry(
            OverflowItem::CloseTab,
            state.connected,
            NOT_CONNECTED,
        ));
    }
    items
}

/// What the frame on the screen adds for as long as it lasts.
#[derive(Clone, Copy, Debug, Default)]
struct Passing {
    /// Herdr 1: the tab has another pane, so one can be closed (F26).
    close_pane: bool,
    /// Herdr 2: the tab has the computer's size.
    fit: bool,
    /// An agent that a host restart ended can go on.
    resume: bool,
}

/// Every row in the order it is drawn.
fn frame_rows(state: &ChromeState, compact: bool, passing: Passing) -> Vec<OverflowEntry> {
    let own = |item| entry(item, state.connected, NOT_CONNECTED);
    let herdr2 = state.kind == HerdrKind::Herdr2;
    let (quote, mut rows): (Vec<_>, Vec<_>) = menu_entries_for_frame(state, compact)
        .into_iter()
        .partition(|row| row.item == OverflowItem::Quote);
    rows.push(own(OverflowItem::PaneMap));
    if herdr2 {
        rows.push(own(OverflowItem::KeepSize));
    }
    rows.push(own(OverflowItem::SwipeArrows));
    rows.extend(quote);
    if passing.close_pane && !herdr2 {
        rows.push(own(OverflowItem::ClosePane));
    }
    if passing.fit && herdr2 {
        rows.push(own(OverflowItem::FitTab));
    }
    if passing.resume {
        rows.push(entry(OverflowItem::Resume, true, NOT_CONNECTED));
    }
    rows
}

impl Smoke {
    /// The open ... menu, anchored under the tab row's right edge; `None`
    /// while closed.
    pub(crate) fn render_overflow_menu(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.render_overflow_menu_at(None, cx)
    }

    pub(in crate::shell) fn render_overflow_menu_at(
        &mut self,
        compact_top: Option<f32>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.shell.frame.overflow_open {
            return None;
        }
        let state = self.chrome_state();
        let herdr2 = state.kind == HerdrKind::Herdr2;
        let catalog = herdr2.then(|| actions::catalog(&self.terminal));
        let current = herdr2
            .then(|| self.core_tabs().into_iter().find(|tab| tab.active))
            .flatten();
        let split = current.as_ref().is_some_and(|tab| tab.panes.len() > 1);
        let mut rows = Vec::new();
        let mut resume = self.resume_row();
        let passing = Passing {
            close_pane: !herdr2 && self.herdr1_tab_split(),
            fit: self.terminal.live.watching,
            resume: resume.is_some(),
        };
        for mut menu_entry in frame_rows(&state, compact_top.is_some(), passing) {
            let item = menu_entry.item;
            if item == OverflowItem::CommandPalette {
                menu_entry.enabled = !self.input_modal()
                    && self
                        .palette_catalog()
                        .iter()
                        .any(|row| row.info.command == Command::Palette && row.available);
                menu_entry.reason = (!menu_entry.enabled).then_some(COMMAND_UNAVAILABLE);
            }
            if item == OverflowItem::Resume {
                if let Some((label, command)) = resume.take() {
                    rows.push(menu_divider().into_any_element());
                    rows.push(overflow_row(rows.len(), menu_entry, label, None, None, cx));
                    rows.push(resume_command(command).into_any_element());
                }
                continue;
            }
            if herdr2 && !split && pane_item(item) {
                continue;
            }
            if let (Some(tab), Some(index)) = (&current, first_panes(item))
                && let Some(name) = tab.blocks.name_of(tab.panes.get(index))
            {
                rows.push(pane_row(
                    rows.len(),
                    (index, name),
                    index == tab.focused_pane,
                    menu_entry.enabled,
                    cx,
                ));
                continue;
            }
            // N panes: a row per pane past the second, after Pane 2.
            if item == OverflowItem::SplitDirection
                && let Some(tab) = &current
            {
                for index in 2..tab.panes.len() {
                    rows.push(pane_row(
                        rows.len(),
                        (
                            index,
                            tab.blocks.name_of(tab.panes.get(index)).unwrap_or_default(),
                        ),
                        index == tab.focused_pane,
                        menu_entry.enabled,
                        cx,
                    ));
                }
            }
            let mut menu_entry = menu_entry;
            if let (Some(catalog), Some(command)) = (&catalog, pane_command(item)) {
                menu_entry.enabled &= catalog
                    .iter()
                    .any(|row| row.info.command == command && row.available);
                if menu_entry.enabled {
                    menu_entry.reason = None;
                } else if menu_entry.reason.is_none() {
                    menu_entry.reason = Some(COMMAND_UNAVAILABLE);
                }
            }
            if let Some(catalog) = &catalog {
                if matches!(
                    item,
                    OverflowItem::Paste | OverflowItem::Reconnect | OverflowItem::SelectText
                ) {
                    rows.push(menu_divider().into_any_element());
                }
                if matches!(item, OverflowItem::NewTab | OverflowItem::Split) {
                    for (_, command, label, keys) in HERDR2_TAB_COMMANDS
                        .into_iter()
                        .filter(|(row, ..)| *row == item)
                    {
                        let enabled = catalog
                            .iter()
                            .any(|row| row.info.command == command && row.available);
                        let command_entry = entry(
                            item,
                            enabled,
                            if state.connected {
                                COMMAND_UNAVAILABLE
                            } else {
                                NOT_CONNECTED
                            },
                        );
                        rows.push(overflow_row(
                            rows.len(),
                            command_entry,
                            label,
                            Some(command),
                            overflow_shortcut(&self.terminal, &self.actions, command, keys),
                            cx,
                        ));
                    }
                    continue;
                }
            }
            let label = if item == OverflowItem::Detach {
                DETACH_LABEL
            } else if item == OverflowItem::ZoomPane && current.as_ref().is_some_and(|t| t.zoomed) {
                "Unzoom pane"
            } else if item == OverflowItem::KeepSize && self.keeps_computer_size() {
                "Always fit to iPad"
            } else if item == OverflowItem::SwipeArrows && self.shell.frame.swipe_arrows {
                "Swipe to scroll"
            } else {
                item.label()
            };
            let keys = match item {
                OverflowItem::Compose => Some(super::compose_sheet::SHORTCUT.to_owned()),
                OverflowItem::PaneMap => Some("⇧⌘M".to_owned()),
                _ => None,
            };
            rows.push(overflow_row(rows.len(), menu_entry, label, None, keys, cx));
            // The panes only the computer shows, by name (#1210): they come
            // and go with what it has open.
            if item == OverflowItem::SwipeArrows
                && let Some(tab) = &current
            {
                let others = tab.blocks.others.iter().enumerate();
                rows.extend(others.map(|(n, pane)| other_row(n, pane)));
            }
        }
        Some(
            div()
                .absolute()
                .top(px(compact_top.unwrap_or(MENU_TOP)))
                .bottom_0()
                .right(px(MENU_RIGHT))
                .w(px(metric::MENU_WIDTH))
                .flex()
                .flex_col()
                .child(
                    div()
                        .id("shell-overflow-menu")
                        .debug_selector(|| "shell-overflow-menu".into())
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(self.shell.indicators.overflow_menu.handle())
                        .occlude()
                        // A press outside the terminal column (the sidebar) closes it.
                        .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                            this.shell.frame.overflow_open = false;
                            cx.notify();
                        }))
                        .py(px(metric::MENU_PADDING))
                        .flex()
                        .flex_col()
                        .rounded(radius::of(radius::POPOVER))
                        .shadow(vec![shadow::POPOVER.box_shadow()])
                        .bg(rgb(color::RAISED))
                        .text_color(rgb(color::TEXT))
                        .children(rows)
                        .child(self.shell.indicators.overflow_menu.thumb()),
                )
                .into_any_element(),
        )
    }

    /// While the menu is open, a transparent layer over the terminal column
    /// takes the press that closes it, so that press neither starts a
    /// selection in the terminal nor reopens the menu from the ... button.
    pub(crate) fn render_overflow_backdrop(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.shell.frame.overflow_open {
            return None;
        }
        Some(
            div()
                .id("shell-overflow-backdrop")
                .debug_selector(|| "shell-overflow-backdrop".into())
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.shell.frame.overflow_open = false;
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .into_any_element(),
        )
    }

    /// Whether Herdr 1's focused tab has two panes or more.
    fn herdr1_tab_split(&self) -> bool {
        crate::board::snapshot(&self.terminal.live).is_some_and(|shown| {
            let tab = shown.focused_tab_id.as_ref();
            shown
                .panes
                .iter()
                .filter(|pane| Some(&pane.tab_id) == tab)
                .count()
                > 1
        })
    }

    fn run_overflow_item(
        &mut self,
        item: OverflowItem,
        split_direction: Option<Command>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let result = match item {
            OverflowItem::Compose => {
                self.open_compose_by_tap(window, cx);
                Ok(())
            }
            OverflowItem::Paste => {
                self.start_paste(false, cx);
                Ok(())
            }
            OverflowItem::PasteImage => {
                self.start_paste(true, cx);
                Ok(())
            }
            OverflowItem::SelectText => {
                self.toggle_selection();
                Ok(())
            }
            OverflowItem::Copy => {
                self.copy_selection(cx);
                Ok(())
            }
            OverflowItem::Quote => {
                self.quote_selection(window, cx);
                Ok(())
            }
            OverflowItem::Find => {
                self.open_find(window, cx);
                Ok(())
            }
            OverflowItem::CommandPalette => {
                self.toggle_palette_from(window, cx, crate::palette::Entry::Overflow)
            }
            OverflowItem::Reconnect => {
                self.reconnect_from_chrome(cx);
                Ok(())
            }
            OverflowItem::CloseTab => self.run_action(Command::CloseTab),
            OverflowItem::Detach => {
                self.detach_core_and_blur(window, cx);
                Ok(())
            }
            OverflowItem::NewTab => self.run_action(Command::Tab),
            OverflowItem::Split => self.run_action(split_direction.unwrap_or(Command::SplitRight)),
            OverflowItem::Pane1 => {
                self.focus_core_pane(0);
                Ok(())
            }
            OverflowItem::Pane2 => {
                self.focus_core_pane(1);
                Ok(())
            }
            OverflowItem::SplitDirection => {
                self.core_command(crate::core::Command::Orientation);
                Ok(())
            }
            OverflowItem::NextPane => self.run_action(Command::NextPane),
            OverflowItem::ZoomPane => self.run_action(Command::Zoom),
            OverflowItem::ClosePane => self.run_action(Command::ClosePane),
            OverflowItem::ResizePanes => self.run_action(Command::ResizeMode),
            OverflowItem::PaneMap => {
                self.open_pane_map(None, window, cx);
                Ok(())
            }
            OverflowItem::FitTab => self.try_core_command(crate::core::Command::TakeSize),
            OverflowItem::KeepSize => {
                self.set_keeps_computer_size(!self.keeps_computer_size(), cx);
                Ok(())
            }
            OverflowItem::SwipeArrows => {
                self.toggle_swipe_arrows(cx);
                Ok(())
            }
            OverflowItem::Resume => {
                self.accept_resume_offer();
                Ok(())
            }
        };
        if let Err(e) = result {
            self.terminal.live.status = e.to_string();
        }
    }

    /// Focuses pane `index` of the drawn tab by its terminal, so a pane that
    /// closed meanwhile never passes the focus to the one in its place.
    fn focus_core_pane(&mut self, index: usize) {
        let tab = self.core_tabs().into_iter().find(|tab| tab.active);
        if let Some(pane) = tab.and_then(|tab| tab.panes.into_iter().nth(index)) {
            self.core_command(crate::core::Command::FocusAddress(pane));
        }
    }

    /// The toolbar's Reconnect guard, shared by the status bar and the menu.
    pub(crate) fn reconnect_from_chrome(&mut self, cx: &mut Context<Self>) {
        if !self.terminal.live.connected && self.terminal.live.version_mismatch.get().is_none() {
            self.shell.shortcuts.status_detail_open = None;
            self.connect_terminal(cx);
        }
    }
}

/// What Resume types, whole, over as many lines as it takes.
fn resume_command(command: impl IntoElement) -> gpui::Div {
    div()
        .debug_selector(|| "resume-command".into())
        .flex_none()
        .px(px(metric::SIDE))
        .pb(px(metric::TIGHT_GAP))
        .text_points(text::SECONDARY)
        .text_color(rgb(color::MUTED))
        .child(command)
}

/// The items shown only while the tab has two panes or more.
fn pane_item(item: OverflowItem) -> bool {
    matches!(
        item,
        OverflowItem::Pane1
            | OverflowItem::Pane2
            | OverflowItem::SplitDirection
            | OverflowItem::NextPane
            | OverflowItem::ZoomPane
            | OverflowItem::ClosePane
            | OverflowItem::ResizePanes
    )
}

/// The catalog command an N-pane item runs: it is enabled as that is.
fn pane_command(item: OverflowItem) -> Option<Command> {
    match item {
        OverflowItem::NextPane => Some(Command::NextPane),
        OverflowItem::ZoomPane => Some(Command::Zoom),
        OverflowItem::ClosePane => Some(Command::ClosePane),
        OverflowItem::ResizePanes => Some(Command::ResizeMode),
        _ => None,
    }
}

/// The place of a pane whose row is an item of its own.
fn first_panes(item: OverflowItem) -> Option<usize> {
    match item {
        OverflowItem::Pane1 => Some(0),
        OverflowItem::Pane2 => Some(1),
        _ => None,
    }
}

/// A pane the iPad cannot draw: named, so it is known to be open.
fn other_row(index: usize, pane: &OtherPane) -> AnyElement {
    div()
        .id(("shell-overflow-other", index))
        .debug_selector(move || format!("shell-overflow-other-{index}"))
        .min_h(px(metric::MENU_ITEM))
        .px(px(metric::SIDE))
        .flex()
        .flex_none()
        .flex_col()
        .justify_center()
        .text_color(rgb(color::DISABLED))
        .child(div().truncate().child(pane.name.clone()))
        .child(div().text_points(text::SECONDARY).child(ONLY_THERE))
        .into_any_element()
}

/// A row that focuses pane `index`, with the name it was given.
fn pane_row(
    position: usize,
    (index, name): (usize, &str),
    focused: bool,
    enabled: bool,
    cx: &mut Context<Smoke>,
) -> AnyElement {
    let number = index + 1;
    let name = match name {
        "" => String::new(),
        name => format!(" · {name}"),
    };
    let label = format!("Pane {number}{name}{}", if focused { " ·" } else { "" });
    div()
        .id(("shell-overflow-item", position))
        .debug_selector(move || format!("shell-overflow-item-Pane {}", index + 1))
        .h(px(metric::MENU_ITEM))
        .px(px(metric::SIDE))
        .flex()
        .flex_none()
        .items_center()
        .text_color(rgb(if enabled {
            color::TEXT
        } else {
            color::DISABLED
        }))
        .child(div().truncate().child(label))
        .children(match index {
            0 => crate::qa_ax::mark(crate::qa_ax::ids::MENU_PANE_1, "Pane 1"),
            1 => crate::qa_ax::mark(crate::qa_ax::ids::MENU_PANE_2, "Pane 2"),
            2 => crate::qa_ax::mark(crate::qa_ax::ids::MENU_PANE_3, "Pane 3"),
            3 => crate::qa_ax::mark(crate::qa_ax::ids::MENU_PANE_4, "Pane 4"),
            4 => crate::qa_ax::mark(crate::qa_ax::ids::MENU_PANE_5, "Pane 5"),
            5 => crate::qa_ax::mark(crate::qa_ax::ids::MENU_PANE_6, "Pane 6"),
            _ => None,
        })
        .menu_hover(enabled)
        .when(enabled, |row| {
            row.on_click(cx.listener(move |this, _, _, cx| {
                this.shell.frame.overflow_open = false;
                this.focus_core_pane(index);
                cx.notify();
            }))
        })
        .into_any_element()
}

fn menu_divider() -> gpui::Div {
    div()
        .flex_none()
        .h(px(metric::LINE))
        .my_1()
        .bg(rgb(color::SEPARATOR))
}

fn overflow_shortcut(
    terminal: &crate::terminal_view::TerminalView,
    actions: &actions::Actions,
    command: Command,
    ipad: &'static str,
) -> Option<String> {
    actions.first_shortcut(terminal, command, ipad)
}

/// The QA id of a split row: both are `OverflowItem::Split`, so the command
/// tells them apart.
fn split_id(command: Option<Command>) -> Option<&'static str> {
    match command? {
        Command::SplitRight => Some(crate::qa_ax::ids::MENU_SPLIT),
        Command::SplitDown => Some(crate::qa_ax::ids::MENU_SPLIT_DOWN),
        _ => None,
    }
}

fn overflow_row(
    index: usize,
    entry: OverflowEntry,
    label: &'static str,
    command: Option<Command>,
    keys: Option<String>,
    cx: &mut Context<Smoke>,
) -> AnyElement {
    let item = entry.item;
    use crate::qa_ax::{self, ids};
    // The checker of the ids reads each constant where it is marked.
    let qa_mark = match split_id(command) {
        Some(ids::MENU_SPLIT_DOWN) => qa_ax::mark(ids::MENU_SPLIT_DOWN, label),
        Some(_) => qa_ax::mark(ids::MENU_SPLIT, label),
        None => item.qa_mark(label),
    };
    div()
        .id(("shell-overflow-item", index))
        .debug_selector(move || format!("shell-overflow-item-{label}"))
        .h(px(metric::MENU_ITEM))
        .px(px(metric::SIDE))
        .flex()
        .flex_none()
        .flex_col()
        .justify_center()
        .text_color(rgb(if entry.enabled {
            color::TEXT
        } else {
            color::DISABLED
        }))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(label)
                .gap(px(metric::INLINE_GAP))
                .when_some(keys, |line, keys| {
                    line.child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(rgb(if entry.enabled {
                                color::MUTED
                            } else {
                                color::DISABLED
                            }))
                            .child(keys),
                    )
                }),
        )
        .children(entry.reason.map(|reason| {
            div()
                .text_points(text::SECONDARY)
                .text_color(rgb(color::DISABLED))
                .child(reason)
        }))
        .children(qa_mark)
        .menu_hover(entry.enabled)
        .when(entry.enabled, |row| {
            row.on_click(cx.listener(move |this, _, window, cx| {
                this.shell.frame.overflow_open = false;
                this.run_overflow_item(item, command, window, cx);
                cx.notify();
            }))
        })
        .into_any_element()
}

#[cfg(test)]
#[path = "overflow_menu_tests.rs"]
mod tests;
