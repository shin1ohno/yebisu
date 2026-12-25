//! The Inbox view of the sidebar, unread marks, row swipes' actions and Esc to
//! an agent that is not focused (docs/parity.md). The rules are in
//! `yebisu_parity::inbox`.
//!
//! `feed` turns what the hosts say into the model's lists, on the app timer
//! right after the terminal poll and not when the sidebar is drawn; `view`
//! draws the switch, the groups and the dots; `store` keeps the read marks.
use crate::{app::Smoke, settings::sidebar_view::SidebarView, shell::sidebar::AgentIdentity};
use gpui::Context;
use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
    time::Instant,
};
use yebisu_parity::inbox::{AgentKey, Effect, Group, Herdr, Inbox, Row};

pub(crate) mod actions;
mod banner;
mod drawer;
mod esc;
mod feed;
mod gesture;
mod store;
pub(crate) mod tabs;
pub(crate) mod view;

/// The longest time between two reads of the hosts' lists when no update
/// arrived: a label or a stopped session may not mark one.
const REFRESH_MS: u64 = 1_000;

/// What the Inbox keeps between frames.
#[derive(Debug, Default)]
pub(crate) struct InboxState {
    model: Inbox,
    store: store::Store,
    /// A host's update arrived since the last read (`note_inbox_update`,
    /// called where `&self` is all there is).
    dirty: Cell<bool>,
    /// The model's clock starts here; its 0 means "before the first list".
    started: Option<Instant>,
    read_ms: u64,
    /// The epoch of each list that is connected now.
    live: BTreeMap<(String, Herdr), String>,
    /// Every list a host ever had here, for a deleted host.
    known: BTreeSet<(String, Herdr)>,
    /// What was drawn last, to draw again only after a change.
    drawn: Vec<(Group, Vec<Row>)>,
    /// Where each agent is in `drawn`.
    index: BTreeMap<AgentKey, (usize, usize)>,
    swipes: gesture::Swipes,
    /// The row the last swipe began on.
    swiping: Option<actions::AgentTarget>,
    escapes: esc::Escapes,
    banners: banner::Banners,
    /// The list is open over the terminal, beside the rail (`drawer`).
    drawer: bool,
    /// The tabs whose folded agents are shown (`tabs`).
    open_tabs: BTreeSet<tabs::TabKey>,
    /// A close brought another terminal to the front and the person has not
    /// touched anything since: what it shows was not looked at yet.
    unasked: bool,
    /// What was in front at that close. While it still is, the close came to
    /// nothing or was about something else, and the person had chosen it.
    closing: Option<AgentIdentity>,
    /// GPUI's window was active at its last paint or activation change.
    window_active: bool,
}

impl InboxState {
    /// The compact layout has a drawer of its own.
    pub(crate) fn close_drawer(&mut self) {
        self.drawer = false;
    }

    /// The window became active or not, or was painted.
    pub(crate) fn note_window(&mut self, active: bool) {
        self.window_active = active;
    }
}

impl Smoke {
    /// A host's reader update arrived (`board.rs`).
    pub(crate) fn note_inbox_update(&self) {
        self.shell.inbox.dirty.set(true);
    }

    /// Runs on the 33 ms app timer, after the terminal poll.
    pub(crate) fn poll_inbox(&mut self, cx: &mut Context<Self>) {
        self.note_agent_in_front();
        self.flush_inbox_marks(cx);
        if self.shell.inbox.store.loading() {
            return;
        }
        let now = self.inbox_now(cx);
        let viewed = self.viewed_agents();
        let state = &self.shell.inbox;
        let due = state.read_ms == 0 || now.saturating_sub(state.read_ms) >= REFRESH_MS;
        let mut effects = Vec::new();
        let read = state.dirty.take() || due;
        if read {
            self.shell.inbox.read_ms = now;
            effects = self.read_hosts(now, &viewed);
        }
        effects.extend(self.shell.inbox.model.viewed(&viewed));
        // The rows change only with a list, a mark, or a pin (which redraws).
        let changed = read || !effects.is_empty();
        self.run_inbox_effects(effects, cx);
        if self.poll_escapes(now) {
            cx.notify();
        }
        self.retain_swipes(cx);
        if changed {
            self.redraw_inbox(cx);
        }
        self.poll_bells(now, &viewed, cx);
        self.open_tapped_banner(now, cx);
        // After the rows: a banner stays only while its row says the same.
        if read {
            self.tell_commands(now, cx);
        }
        if self.poll_banners(now, &viewed, cx) {
            cx.notify();
        }
    }

    /// The model's time: milliseconds since the first poll, from 1.
    fn inbox_now(&mut self, cx: &Context<Self>) -> u64 {
        let now = cx.background_executor().now();
        self.shell.inbox.started.get_or_insert(now);
        self.inbox_clock(cx)
    }

    /// The same time for a draw, which cannot start the clock.
    fn inbox_clock(&self, cx: &Context<Self>) -> u64 {
        let now = cx.background_executor().now();
        let started = self.shell.inbox.started.unwrap_or(now);
        u64::try_from(now.saturating_duration_since(started).as_millis())
            .unwrap_or(u64::MAX)
            .saturating_add(1)
    }

    fn run_inbox_effects(&mut self, effects: Vec<Effect>, cx: &mut Context<Self>) {
        for effect in effects {
            match effect {
                Effect::Save => self.shell.inbox.store.changed(),
                Effect::Banner(banner) => {
                    let now = self.inbox_now(cx);
                    self.show_banner(banner, now, cx);
                }
                // `herdr.seen` needs a call the pinned client lacks: the mark
                // stays on this iPad.
                Effect::WriteSeen { .. } => {}
            }
        }
        self.flush_inbox_marks(cx);
    }

    /// Asks for a frame when the rows differ from the last ones.
    pub(crate) fn redraw_inbox(&mut self, cx: &mut Context<Self>) {
        let rows = self.inbox_sections();
        if self.shell.inbox.drawn != rows {
            self.shell.inbox.index = rows
                .iter()
                .enumerate()
                .flat_map(|(group, (_, rows))| {
                    let place = move |(at, row): (usize, &Row)| (row.key.clone(), (group, at));
                    rows.iter().enumerate().map(place)
                })
                .collect();
            self.shell.inbox.drawn = rows;
            cx.notify();
        }
    }

    /// The Inbox's groups with their rows, in display order.
    pub(crate) fn inbox_sections(&self) -> Vec<(Group, Vec<Row>)> {
        let state = &self.shell.inbox;
        let pins = &self.shell.sidebar;
        let order = if pins.host_order.is_empty() {
            &self.setup.hosts
        } else {
            &pins.host_order
        };
        state.model.sections(
            &|key| {
                let epoch = state.live.get(&(key.host.clone(), key.herdr))?;
                pins.pin_index(&feed::identity(key), epoch)
            },
            &|key| {
                let host = feed::identity(key).host;
                let at = order.iter().position(|saved| *saved == host);
                at.unwrap_or(usize::MAX)
            },
        )
    }

    /// The groups as they were drawn last.
    pub(crate) fn shown_inbox(&self) -> &[(Group, Vec<Row>)] {
        &self.shell.inbox.drawn
    }

    /// The unread agents, for the dots outside the Inbox.
    pub(crate) fn unread_agents(&self) -> BTreeSet<AgentIdentity> {
        self.shell
            .inbox
            .drawn
            .iter()
            .flat_map(|(_, rows)| rows)
            .filter(|row| row.unread)
            .map(|row| feed::identity(&row.key))
            .collect()
    }

    /// Shows the Hosts list or the Inbox; the settings store keeps it.
    pub(crate) fn show_sidebar_view(&mut self, view: SidebarView, cx: &mut Context<Self>) {
        self.shell.sidebar.view = view;
        self.shell.sidebar.close_menus();
        self.close_swipes(cx);
        cx.notify();
    }

    /// The agents drawn in front of the person: the window and the app are
    /// active, their terminal is open and connected, and nothing covers it.
    fn viewed_agents(&self) -> BTreeSet<AgentKey> {
        let terminal = &self.terminal;
        let covered = self.input_modal()
            || self.actions.palette.is_open()
            || self.shell.fit.mods_open
            || self.compact_panel_open()
            || self.shell.inbox.drawer
            || self.search_open();
        if !self.shell.inbox.window_active
            || self.brought_unasked()
            || !self.notifications.active
            || covered
            || !terminal.open
            || !terminal.live.connected
            || terminal.reconnect.suspended
        {
            return BTreeSet::new();
        }
        let Some((snapshot, surface)) = terminal.coherent_frame() else {
            return BTreeSet::new();
        };
        let host = &terminal.reconnect.target;
        let name = |pane: &String| match &terminal.core {
            Some(core) if terminal.core_mode => feed::core_key(host, core.name(), pane),
            _ => feed::daemon_key(host, pane),
        };
        // A tab of one pane may come without a list of its panes.
        let only = surface.panes.is_empty();
        let only = snapshot.focused_pane_id.iter().filter(|_| only);
        let drawn = surface.panes.iter().map(|pane| &pane.pane_id);
        drawn.chain(only).map(name).collect()
    }

    /// The focused pane of the terminal on screen, as AGENTS names it.
    pub(in crate::shell) fn pane_in_front(&self) -> Option<AgentIdentity> {
        let terminal = &self.terminal;
        let focused = crate::board::snapshot(&terminal.live)?
            .focused_pane_id
            .as_deref()?;
        let host = terminal.reconnect.target.clone();
        let pane = match &terminal.core {
            Some(core) if terminal.core_mode => feed::core_key(&host, core.name(), focused).pane,
            _ => focused.to_owned(),
        };
        let kind = terminal.herdr_kind();
        Some(AgentIdentity { host, kind, pane })
    }

    /// Tells AGENTS which agent the person is at, before a list that marks
    /// it as seen is recorded.
    pub(crate) fn note_agent_in_front(&self) {
        if let Some(id) = self.pane_in_front() {
            self.shell.sidebar.note_opened(id);
        }
    }

    /// Whether `id` is the focused agent of the terminal on screen.
    pub(crate) fn agent_in_front(&self, id: &AgentIdentity) -> bool {
        self.pane_in_front().as_ref() == Some(id)
    }

    /// The person closed something; the next thing in front was not chosen.
    pub(crate) fn note_close(&mut self) {
        self.shell.inbox.unasked = true;
        self.shell.inbox.closing = self.pane_in_front();
    }

    /// Whether a close, and not the person, brought up what is in front.
    fn brought_unasked(&self) -> bool {
        let state = &self.shell.inbox;
        state.unasked && (state.closing.is_none() || state.closing != self.pane_in_front())
    }

    /// The person touched the window or pressed a key.
    pub(crate) fn note_person(&mut self) {
        self.notifications.drop_tapped();
        self.shell.inbox.banners.drop_tapped();
        self.shell.inbox.unasked = false;
    }

    pub(crate) fn inbox_drawer_open(&self) -> bool {
        self.shell.inbox.drawer
    }

    /// A deleted saved host (#250): nothing of it stays in the Inbox.
    pub(crate) fn forget_inbox_host(&mut self, host: &str, cx: &mut Context<Self>) {
        let state = &mut self.shell.inbox;
        let of_host = |list: &str| feed::saved_host(list) == host;
        let mut lists = state.known.clone();
        lists.extend(
            state
                .model
                .marks()
                .iter()
                .map(|mark| (mark.key.host.clone(), mark.key.herdr)),
        );
        state.escapes.forget(host);
        state.open_tabs.retain(|(list, ..)| !of_host(list));
        let mut effects = Vec::new();
        for (list, herdr) in lists.into_iter().filter(|(list, _)| of_host(list)) {
            effects.extend(state.model.forget(&list, herdr));
            state.known.remove(&(list.clone(), herdr));
            state.live.remove(&(list, herdr));
        }
        self.forget_banners(host);
        self.run_inbox_effects(effects, cx);
    }
}

#[cfg(test)]
#[path = "inbox_tests.rs"]
pub(crate) mod tests;
