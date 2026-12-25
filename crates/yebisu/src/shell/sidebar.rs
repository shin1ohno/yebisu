//! L3: hosts > spaces > AGENTS. Owner: L3.
//!
//! This file holds the contract items (docs/layout-contracts.md section 5)
//! and the receive-order memory. `model` builds host, space and agent rows
//! from daemon snapshots; `target` resolves notification targets by
//! identity; `view` draws the rows and routes taps.
use super::{
    HerdrKind,
    sidebar_status::{AgentGroup, SidebarStatus},
};
use crate::hosts::HostName;
use std::{
    cell::RefCell,
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet},
};

pub(crate) mod agent_icon;
pub(crate) mod agent_menu;
mod agent_row;
pub(crate) mod cursor;
pub(crate) mod family_rows;
pub(crate) mod forward_row;
pub(crate) mod grouping;
mod host_move;
pub(crate) mod icons;
pub(crate) mod long_press;
pub(crate) mod machine;
pub(crate) mod model;
pub(crate) mod notes;
pub(crate) mod pins;
mod section;
pub(crate) mod steps;
pub(crate) mod target;
pub(crate) mod terminals;
pub(crate) mod view;
pub(crate) mod worktrees;

/// AGENTS row height in points (SidebarSpec 5).
pub(crate) const AGENT_ROW_HEIGHT: f32 = 44.;
/// Host row height in points (SidebarSpec 2).
pub(crate) const HOST_ROW_HEIGHT: f32 = 64.;
/// Space row height in points (SidebarSpec 3).
pub(crate) const SPACE_ROW_HEIGHT: f32 = 56.;

/// Sidebar memory that outlives one frame: the saved Hosts order and the
/// order in which this iPad received each agent's status changes.
///
/// The receive order is recorded when an update arrives (`board.rs`
/// `record_board`, called for every host's reader update), not when the list
/// is drawn: a collapsed or hidden sidebar must not reorder AGENTS by
/// snapshot position (review SF-1). `record_board` takes `&self`, so the
/// order sits in a `RefCell`; nothing re-enters it.
#[derive(Debug, Default)]
pub(crate) struct SidebarState {
    /// Settings › Sidebar as stored (Wave 0a): the settings sheet writes it
    /// through `apply_settings`, a load sets it, the sidebar draws by it.
    pub(crate) density: crate::settings::sidebar_density::SidebarDensity,
    /// The Hosts / Inbox switch as stored (docs/parity.md).
    pub(crate) view: crate::settings::sidebar_view::SidebarView,
    /// The headings of AGENTS, and HOSTS folded by its own, as stored.
    pub(crate) agent_groups: crate::settings::agent_groups::AgentGroups,
    pub(crate) hosts_folded: bool,
    revealed: Option<section::Shown>,
    followed: Option<section::Shown>,
    /// The row the keyboard is on (`cursor`).
    cursor: Option<cursor::At>,
    /// Saved Hosts order (L7's Hosts list); hosts not in it follow by name.
    pub(crate) host_order: Vec<String>,
    /// The open long-press menu of a host or space row (L6, Q8).
    pub(crate) long_press: Option<long_press::LongPressMenu>,
    /// The open Close Space confirmation (#231).
    pub(crate) close_confirm: Option<super::space_close::CloseConfirm>,
    order: RefCell<ReceiveOrder>,
    collapsed_hosts: BTreeSet<String>,
    selected_host: String,
    pins: RefCell<pins::Pins>,
    pin_store: pins::Store,
    mutes: RefCell<pins::Pins>,
    mute_store: pins::Store,
    pub(in crate::shell) agent_menu: Option<agent_menu::AgentMenu>,
    /// The agents whose helpers are folded away (`family_rows.rs`).
    pub(in crate::shell) folded: BTreeSet<AgentIdentity>,
    /// The row under the last press, which its menu does not cover.
    pub(crate) pressed: Option<long_press::Pressed>,
}

#[derive(Debug, Default)]
struct ReceiveOrder {
    received: BTreeMap<AgentIdentity, Seen>,
    /// The agent on screen, and the daemon's boot while its row keeps its
    /// place in Done.
    opened: Option<(AgentIdentity, Option<String>)>,
    /// The helper that was looked at last from there, in no tab of its own.
    looked: Option<AgentIdentity>,
    /// Boot of the batch already taken for each connection.
    batches: BTreeMap<(String, HerdrKind), String>,
    counter: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Seen {
    status: SidebarStatus,
    seq: u64,
    stamp: u64,
}

/// One agent as a daemon reported it: pane id (Herdr 2: terminal address),
/// status, and that daemon's own change sequence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Observed {
    pub(crate) pane: String,
    pub(crate) status: SidebarStatus,
    pub(crate) seq: u64,
}

impl SidebarState {
    /// Closes a row's open menu or its Close Space question.
    pub(crate) fn dismiss_menus(&mut self) {
        self.long_press = None;
        self.agent_menu = None;
        self.close_confirm = None;
    }

    pub(super) fn host_collapsed(&self, host: &str) -> bool {
        self.collapsed_hosts.contains(host)
    }

    pub(super) fn toggle_host(&mut self, host: &str) {
        if !self.collapsed_hosts.remove(host) {
            self.collapsed_hosts.insert(host.to_owned());
        }
    }

    pub(super) fn reveal_host(&mut self, host: &str) {
        self.collapsed_hosts.remove(host);
    }

    /// A deleted saved host (#250): nothing of it stays in the sidebar's
    /// memory. Its agent pins go too; the caller saves them.
    pub(crate) fn forget_host(&mut self, host: &str) {
        self.forget(host, HerdrKind::Herdr1);
        self.forget(host, HerdrKind::Herdr2);
        self.collapsed_hosts.remove(host);
        self.host_order.retain(|saved| saved != host);
        self.folded.retain(|id| id.host != host);
        if self.selected_host == host {
            self.selected_host.clear();
        }
        for marks in [&self.pins, &self.mutes] {
            if let Ok(mut marks) = marks.try_borrow_mut() {
                marks.forget_host(host);
            }
        }
    }

    pub(super) fn notice_selected_host(&mut self, host: &str) {
        if self.selected_host != host {
            self.selected_host = host.to_owned();
            self.reveal_host(host);
        }
    }

    pub(crate) fn sidebar_row_height(&self, base: f32) -> f32 {
        use crate::settings::sidebar_density::SidebarDensity;
        let scale = super::text_size::interface_scale();
        // SidebarSpec.dc.html:27–30 defines Dense. Roomy adds one 8 pt gap.
        match self.density {
            SidebarDensity::Dense => row_height(base, scale),
            SidebarDensity::Roomy => row_height(base, scale) + super::style::metric::INLINE_GAP,
        }
    }

    /// Closes the row menus: the rows they were opened for change.
    pub(crate) fn close_menus(&mut self) {
        self.long_press = None;
        self.agent_menu = None;
    }

    fn menu_open(&self) -> bool {
        self.long_press.is_some() || self.agent_menu.is_some()
    }

    pub(crate) fn is_agent_pinned(&self, id: &AgentIdentity, boot: &str) -> bool {
        self.pin_index(id, boot).is_some()
    }

    /// What the Herdr 2 sessions said last about their terminals.
    pub(crate) fn take_core_pins(&self, cores: BTreeMap<(String, String), pins::CorePins>) {
        if let Ok(mut pins) = self.pins.try_borrow_mut() {
            pins.take_cores(cores);
        }
    }

    /// The same for the muted ones (`herdr.mute`).
    pub(crate) fn take_core_mutes(&self, cores: BTreeMap<(String, String), pins::CorePins>) {
        if let Ok(mut mutes) = self.mutes.try_borrow_mut() {
            mutes.take_cores(cores);
        }
    }

    /// Whether the person turned this agent's alerts off.
    pub(crate) fn is_agent_muted(&self, id: &AgentIdentity, boot: &str) -> bool {
        self.mutes.borrow().index(id, boot).is_some()
    }

    fn shelf(&mut self, shelf: pins::Shelf) -> (&RefCell<pins::Pins>, &mut pins::Store) {
        match shelf {
            pins::Shelf::Pins => (&self.pins, &mut self.pin_store),
            pins::Shelf::Mutes => (&self.mutes, &mut self.mute_store),
        }
    }

    /// An agent's place among the pins, newest first; `None` when unpinned.
    pub(crate) fn pin_index(&self, id: &AgentIdentity, boot: &str) -> Option<usize> {
        self.pins.borrow().index(id, boot)
    }

    /// Records one snapshot of a connection (see `ReceiveOrder::observe`).
    pub(crate) fn observe(&self, host: &str, kind: HerdrKind, boot: &str, agents: &[Observed]) {
        if let Ok(mut order) = self.order.try_borrow_mut() {
            order.observe(host, kind, boot, agents);
        }
    }

    /// Drops a connection's memory; the next snapshot is a first batch.
    pub(crate) fn forget(&self, host: &str, kind: HerdrKind) {
        if let Ok(mut order) = self.order.try_borrow_mut() {
            order.forget(host, kind);
        }
    }

    /// The person is at the agent `id`.
    pub(crate) fn note_opened(&self, id: AgentIdentity) {
        if let Ok(mut order) = self.order.try_borrow_mut()
            && order
                .opened
                .as_ref()
                .is_none_or(|(opened, _)| *opened != id)
        {
            order.opened = Some((id, None));
            order.looked = None;
        }
    }

    /// The person opened a row: `helper` is only looked at, over `front`.
    pub(crate) fn note_looked(&self, front: AgentIdentity, helper: Option<AgentIdentity>) {
        self.note_opened(front);
        if let Ok(mut order) = self.order.try_borrow_mut() {
            order.looked = helper;
        }
    }

    /// The helper looked at last while `front` is in front.
    pub(super) fn looked_at(&self, front: &AgentIdentity) -> Option<AgentIdentity> {
        let order = self.order.try_borrow().ok()?;
        let (opened, _) = order.opened.as_ref()?;
        order.looked.clone().filter(|_| opened == front)
    }

    /// The status `row` sorts by: one that is Idle only because the person
    /// opened it stays among the Done ones while they are at it, so the row
    /// they just tapped does not leave.
    pub(crate) fn place_of(&self, row: &AgentRow) -> SidebarStatus {
        let held = self.order.try_borrow().is_ok_and(|order| {
            order
                .opened
                .as_ref()
                .is_some_and(|(id, held)| held.is_some() && *id == row.identity)
        });
        match row.status {
            SidebarStatus::Idle if held => SidebarStatus::Done,
            status => status,
        }
    }

    /// This iPad's receive number for an agent (0 = first batch or unseen).
    pub(crate) fn received(&self, id: &AgentIdentity) -> u64 {
        self.order
            .try_borrow()
            .map_or(0, |order| order.received(id))
    }
}

impl ReceiveOrder {
    /// Records one snapshot of a connection. The first batch after a
    /// connection (or a daemon restart) is stamped 0, so it orders by host
    /// and name; later changes get this iPad's next receive number. A
    /// daemon's `seq` is compared only with the same agent's previous `seq`,
    /// never with another daemon's.
    fn observe(&mut self, host: &str, kind: HerdrKind, boot: &str, agents: &[Observed]) {
        let key = (host.to_owned(), kind);
        let initial = self.batches.get(&key).is_none_or(|seen| seen != boot);
        if initial {
            self.forget(host, kind);
            self.batches.insert(key, boot.to_owned());
        }
        self.received.retain(|id, _| {
            id.host != host || id.kind != kind || agents.iter().any(|a| a.pane == id.pane)
        });
        for agent in agents {
            let id = AgentIdentity {
                host: host.to_owned(),
                kind,
                pane: agent.pane.clone(),
            };
            let before = self.received.get(&id).copied();
            let changed =
                before.is_none_or(|seen| seen.status != agent.status || seen.seq != agent.seq);
            if !changed {
                continue;
            }
            let was = before.map(|seen| seen.status);
            let mut held = None;
            if let Some((opened, kept)) = &mut self.opened
                && *opened == id
            {
                // Herdr 2's batches name a connection, not the daemon's run.
                let same =
                    (kept.as_ref()).is_some_and(|kept| kept == boot || kind == HerdrKind::Herdr2);
                let keeps = agent.status == SidebarStatus::Idle
                    && (same || was == Some(SidebarStatus::Done));
                *kept = keeps.then(|| boot.to_owned());
                held = before.filter(|_| keeps).map(|seen| seen.stamp);
            }
            let stamp = if initial {
                0
            } else if let Some(stamp) = held {
                stamp
            } else {
                self.counter = self.counter.saturating_add(1);
                self.counter
            };
            self.received.insert(
                id,
                Seen {
                    status: agent.status,
                    seq: agent.seq,
                    stamp,
                },
            );
        }
    }

    fn forget(&mut self, host: &str, kind: HerdrKind) {
        self.received
            .retain(|id, _| id.host != host || id.kind != kind);
        self.batches.remove(&(host.to_owned(), kind));
    }

    fn received(&self, id: &AgentIdentity) -> u64 {
        self.received.get(id).map_or(0, |seen| seen.stamp)
    }
}

/// (host, kind, pane id or address), D8.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct AgentIdentity {
    pub(crate) host: String,
    pub(crate) kind: HerdrKind,
    pub(crate) pane: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AgentRow {
    pub(crate) identity: AgentIdentity,
    pub(crate) name: String,
    /// From 1; 0 for an agent in no tab.
    pub(crate) tab: u64,
    pub(crate) status: SidebarStatus,
    pub(crate) received: u64,
    /// The agent's kind, drawn before its name.
    pub(crate) icon: agent_icon::AgentIcon,
}

/// AGENTS order: status (Q5), then newest received first; a first batch
/// (equal receive numbers) by host, then name.
pub(crate) fn agent_order(a: &AgentRow, b: &AgentRow) -> Ordering {
    agent_order_in(a, b, &|_| 0, None, None)
}

/// `agent_order` with the hosts ranked by `host_rank` (the saved Hosts
/// order) before their names.
pub(crate) fn agent_order_in(
    a: &AgentRow,
    b: &AgentRow,
    host_rank: &dyn Fn(&AgentIdentity) -> usize,
    a_pin: Option<usize>,
    b_pin: Option<usize>,
) -> Ordering {
    let a_group = AgentGroup::of(a.status, a_pin.is_some());
    let b_group = AgentGroup::of(b.status, b_pin.is_some());
    let group_order = if a_pin.is_none() && b_pin.is_none() {
        a.status.rank().cmp(&b.status.rank())
    } else {
        a_group.cmp(&b_group)
    };
    group_order
        .then_with(|| {
            if a_group == AgentGroup::Pinned && b_group == AgentGroup::Pinned {
                a_pin.cmp(&b_pin)
            } else {
                Ordering::Equal
            }
        })
        .then_with(|| b.received.cmp(&a.received))
        .then_with(|| host_rank(&a.identity).cmp(&host_rank(&b.identity)))
        .then_with(|| a.identity.host.cmp(&b.identity.host))
        .then_with(|| a.name.cmp(&b.name))
        .then_with(|| a.identity.kind.cmp(&b.identity.kind))
        .then_with(|| a.tab.cmp(&b.tab))
        .then_with(|| a.identity.pane.cmp(&b.identity.pane))
}

/// Q5 order, newest received first within one status.
pub(crate) fn order_agents(rows: &mut [AgentRow]) {
    rows.sort_by(agent_order);
}

/// Shown name: a tab/pane suffix only when names collide. `all` is the
/// rows of the same space; only rows of the same connection can collide.
pub(crate) fn display_name(row: &AgentRow, all: &[AgentRow]) -> String {
    let collides = all.iter().any(|other| {
        other.identity != row.identity
            && other.name == row.name
            && other.identity.host == row.identity.host
            && other.identity.kind == row.identity.kind
    });
    if collides {
        let tab = match row.tab {
            0 => String::new(),
            tab => format!(" · tab {tab}"),
        };
        format!("{}{tab} · pane {}", row.name, row.identity.pane)
    } else {
        row.name.clone()
    }
}

/// Spoken name: always includes the pane, and the tab of one in a tab (S-8).
pub(crate) fn accessibility_name(row: &AgentRow, host: &HostName) -> String {
    let kind = match row.identity.kind {
        HerdrKind::Herdr1 => "",
        HerdrKind::Herdr2 => ", Herdr 2",
    };
    let tab = match row.tab {
        0 => String::new(),
        tab => format!(", tab {tab}"),
    };
    format!(
        "{}, {}{tab}, pane {}, {host}{kind}",
        row.name,
        row.status.label(),
        row.identity.pane,
    )
}

/// Row height for a text scale (1.0 = default), S-11. A row never gets
/// shorter than its base touch height.
pub(crate) fn row_height(base: f32, text_scale: f32) -> f32 {
    if text_scale.is_finite() && text_scale > 1. {
        base * text_scale
    } else {
        base
    }
}

#[cfg(test)]
#[path = "sidebar_tests.rs"]
pub(crate) mod tests;
