//! Option-Command-1 to 9 go to the agents in the order AGENTS lists them
//! (#891), and Option held by itself puts those numbers on the rows (#890).
use super::{
    sidebar::{AgentIdentity, family_rows, view::SidebarRows},
    sidebar_status::SidebarStatus,
    style::{color, metric, radius, text},
    text_size::TextPoints,
};
use crate::{app::Smoke, settings::sidebar_view::SidebarView};
use gpui::{
    AnyElement, Context, Keystroke, Modifiers, ModifiersChangedEvent, Subscription, Window, div,
    prelude::*, px, rgb,
};
use sheprd_commands::Command;
use std::time::Duration;

/// As Settings › Shortcuts shows the keys.
pub(crate) const SHORTCUTS: &str = "⌥⌘1–9";
/// Option types characters too: it numbers the rows only once held this long
/// with no other key.
const HELD: Duration = Duration::from_millis(300);
const NUMBERED: usize = 9;

#[derive(Default)]
pub(crate) struct AgentKeysState {
    /// The rows show their numbers.
    shown: bool,
    /// The agents as drawn, while the rows show their numbers.
    order: Vec<AgentIdentity>,
    /// Counts changes, so a release cancels the wait of the press before it.
    serial: u64,
    keys: Option<Subscription>,
}

impl std::fmt::Debug for AgentKeysState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentKeysState")
            .field("shown", &self.shown)
            .finish_non_exhaustive()
    }
}

fn agent_number(key: &Keystroke) -> Option<u8> {
    let wanted = Modifiers {
        alt: true,
        platform: true,
        ..Modifiers::default()
    };
    (key.modifiers == wanted)
        .then(|| key.key.parse().ok())
        .flatten()
        .filter(|number| (1..=9).contains(number))
}

impl Smoke {
    fn end_agent_numbers(&mut self, cx: &mut Context<Self>) {
        let state = &mut self.shell.agent_keys;
        state.serial = state.serial.wrapping_add(1);
        if std::mem::take(&mut state.shown) {
            cx.notify();
        }
    }

    /// A modifier went down or up, whatever has the focus.
    pub(crate) fn option_changed(&mut self, event: &ModifiersChangedEvent, cx: &mut Context<Self>) {
        self.end_agent_numbers(cx);
        if event.modifiers != Modifiers::alt() {
            return;
        }
        let serial = self.shell.agent_keys.serial;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(HELD).await;
            // The view may be gone with its window.
            let _ = this.update(cx, |this, cx| {
                if this.shell.agent_keys.serial == serial {
                    this.shell.agent_keys.shown = true;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Takes the agents' keys before sheets, fields and the terminal, as the
    /// zoom keys are (text_scale.rs).
    pub(crate) fn install_agent_keys(&mut self, window: &Window, cx: &mut Context<Self>) {
        // iPadOS reports no release to a window in the background.
        if !window.is_window_active() {
            self.shell.agent_keys.shown = false;
            self.shell.agent_keys.serial = self.shell.agent_keys.serial.wrapping_add(1);
        }
        if self.shell.agent_keys.keys.is_some() {
            return;
        }
        let owner = window.window_handle();
        let view = cx.entity().downgrade();
        self.shell.agent_keys.keys = Some(cx.intercept_keystrokes(move |event, window, app| {
            if window.window_handle() != owner {
                return;
            }
            let _ = view.update(app, |this, cx| {
                this.end_agent_numbers(cx);
                let Some(number) = agent_number(&event.keystroke) else {
                    return;
                };
                if this.terminal_claims_command_keys(window)
                    || this.input_modal()
                    || this.actions.palette.is_open()
                    || this.terminal.input.composition.marked.is_some()
                {
                    return;
                }
                cx.stop_propagation();
                window.prevent_default();
                this.actions.host_keys.clear_press();
                this.jump_by_key(Command::AgentNumber(number), cx);
            });
        }));
    }

    /// The agents in the order the sidebar draws them, in its Hosts view or
    /// its Inbox. A shell drawn only as an agent's helper has no place.
    pub(super) fn drawn_agents(&self, rows: &SidebarRows) -> Vec<AgentIdentity> {
        let sidebar = &self.shell.sidebar;
        if sidebar.view == SidebarView::Inbox {
            return self.inbox_agents(&rows.agents);
        }
        let name = |host: &str| self.setup.host_name(host);
        family_rows::grouped(
            rows.families.clone(),
            sidebar.agent_groups,
            &rows.hosts,
            name,
        )
        .into_iter()
        .flat_map(|(_, rows)| rows)
        .filter(|row| row.depth == 0 || row.line.row.status != SidebarStatus::NoStatus)
        .map(|row| row.line.row.identity)
        .collect()
    }

    /// The rows the list is about to draw, noting which agents show a number.
    pub(super) fn numbered_rows(&mut self, query: &str) -> SidebarRows {
        let rows = self.sidebar_rows(query);
        self.shell.agent_keys.order = if self.shell.agent_keys.shown {
            self.drawn_agents(&rows)
        } else {
            Vec::new()
        };
        rows
    }

    /// The agent row, with its number while Option is held.
    pub(super) fn numbered(&self, id: &AgentIdentity, row: AnyElement) -> AnyElement {
        let place = self.shell.agent_keys.order.iter().position(|at| at == id);
        let Some(index) = place.filter(|index| *index < NUMBERED) else {
            return row;
        };
        let number = index + 1;
        div()
            .relative()
            .flex_none()
            .child(row)
            .child(
                div()
                    .absolute()
                    .left(px(metric::TIGHT_GAP))
                    .top(px(metric::TIGHT_GAP))
                    .debug_selector(move || format!("agent-number-{number}"))
                    .px(px(metric::TIGHT_GAP))
                    .rounded(radius::of(radius::CONTROL))
                    .bg(rgb(color::ACCENT))
                    .text_points(text::SMALL)
                    .text_color(rgb(color::BACKGROUND))
                    .child(number.to_string()),
            )
            .into_any_element()
    }
}

#[cfg(test)]
#[path = "agent_keys_tests.rs"]
mod tests;
