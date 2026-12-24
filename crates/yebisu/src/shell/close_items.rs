//! Where a tab's or a terminal's Close is listed beside the controls that
//! had one before (F25, F26): an agent row's menu closes that terminal, and
//! a space row's menu opens the list of the space's terminals to close one.
//! Each only asks; `close_ask.rs` has the question and the close.
use super::{
    HerdrKind,
    close_ask::Shown,
    herdr2_frame::session::{agent_name, split_pane_identity, split_space_identity},
    host_menus::MenuScope,
    sidebar::{
        agent_menu::AgentMenu,
        long_press::{LongPressMenu, PressedRow},
        model::CAPTION_LIMIT,
        view::SidebarTap,
    },
    style::{color, metric, radius, shadow, text},
};
use crate::shell::text_size::TextPoints as _;
use crate::{actions::current_core_session, app::Smoke, board::snapshot, core::TabInfo};
use gpui::{
    AnyElement, Context, Pixels, Point, Role, anchored, deferred, div, prelude::*, px, rgb,
};
use sheprd_client::text::safe_text;

const OTHER_HOST: &str = "Select this host first";
const OTHER_SPACE: &str = "Open this space first";
const NOT_CONNECTED: &str = "Not connected";
const LIST_WIDTH: f32 = 280.;
const LIST_MAX_HEIGHT: f32 = 360.;

/// The terminals of one space, listed to close one of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Picker {
    pub(crate) shown: Shown,
    /// Each terminal's id and the name its row shows.
    pub(crate) rows: Vec<(String, String)>,
    pub(crate) at: Point<Pixels>,
}

impl Smoke {
    /// The terminal an agent row's menu closes, or why it cannot: the row
    /// must be of the selected host, on the connection it was drawn from
    /// and, on Herdr 2, of the session that connection serves.
    pub(crate) fn agent_close_target(
        &self,
        menu: &AgentMenu,
    ) -> Result<(Shown, String), &'static str> {
        let SidebarTap::Agent {
            host,
            boot,
            generation,
            ..
        } = &menu.tap
        else {
            return Err(NOT_CONNECTED);
        };
        let now = self.close_shown();
        if *host != now.host || menu.id.kind != now.kind {
            return Err(OTHER_HOST);
        }
        if *generation != now.generation || !self.terminal.live.connected {
            return Err(NOT_CONNECTED);
        }
        let id = match menu.id.kind {
            HerdrKind::Herdr1 => menu.id.pane.clone(),
            HerdrKind::Herdr2 => {
                let served = self.terminal.core.as_ref().map(|core| core.name());
                let (session, address) = split_pane_identity(&menu.id.pane);
                if Some(session) != served {
                    return Err(OTHER_SPACE);
                }
                address.to_owned()
            }
        };
        let shown = Shown {
            host: host.clone(),
            kind: menu.id.kind,
            boot: boot.clone(),
            generation: *generation,
        };
        Ok((shown, id))
    }

    /// An agent row menu's Close Terminal, after the items it had before.
    pub(crate) fn agent_close_item(&self, menu: &AgentMenu, cx: &mut Context<Self>) -> AnyElement {
        let target = self.agent_close_target(menu);
        let reason = target.as_ref().err().copied();
        let at = menu.at;
        item("sidebar-agent-close", "Close Terminal", reason)
            .children(crate::qa_ax::mark(
                crate::qa_ax::ids::SIDEBAR_AGENT_CLOSE,
                "Close terminal",
            ))
            .when_some(target.ok(), |row, (shown, id)| {
                row.on_click(cx.listener(move |this, _, window, cx| {
                    this.shell.sidebar.agent_menu = None;
                    window.dismiss_virtual_keyboard();
                    let name = this.terminal_name(shown.kind, &id);
                    let asked = this.ask_close_terminal(shown.clone(), &id, &name, Some(at));
                    if let Err(error) = asked {
                        this.terminal.live.status = error.to_string();
                    }
                    cx.notify();
                }))
            })
            .into_any_element()
    }

    /// What a terminal is called where it is closed.
    pub(super) fn terminal_name(&self, kind: HerdrKind, id: &str) -> String {
        // The name given to its pane first, as on its row and its frame.
        let session = current_core_session(&self.terminal);
        let given = session.and_then(|session| session.pane_title(id).map(str::to_owned));
        match kind {
            HerdrKind::Herdr1 => self.herdr1_terminal_name(id),
            HerdrKind::Herdr2 => self
                .terminal
                .core
                .as_ref()
                .filter(|_| given.is_none())
                .and_then(|core| {
                    let status = core
                        .statuses()?
                        .into_iter()
                        .find(|status| status.address == id && status.status.is_some())?;
                    let facts = core.facts();
                    let fact = facts.get(core.name()).and_then(|facts| facts.get(id));
                    Some(agent_name(&status, fact, None))
                })
                .filter(|name| name != id)
                .or(given)
                .unwrap_or_default(),
        }
    }

    /// The terminals of the space row `shown`, in the order of its tabs:
    /// "2 · claude", the tab's number and the terminal's name.
    pub(crate) fn space_terminals(&self, shown: &MenuScope) -> Vec<(String, String)> {
        let Some(space) = shown.space.as_deref() else {
            return Vec::new();
        };
        let now = self.close_shown();
        if shown.host != now.host || !self.terminal.live.connected {
            return Vec::new();
        }
        let row = |number: usize, name: String| {
            let name = safe_text(&name, CAPTION_LIMIT);
            format!("{number} · {}", name.trim())
        };
        match now.kind {
            HerdrKind::Herdr1 => {
                let Some(live) = snapshot(&self.terminal.live) else {
                    return Vec::new();
                };
                let tabs = live.tabs.iter().filter(|tab| tab.workspace_id == space);
                tabs.flat_map(|tab| {
                    live.panes
                        .iter()
                        .filter(|pane| pane.tab_id == tab.tab_id)
                        .map(|pane| {
                            let name = self.herdr1_terminal_name(&pane.pane_id);
                            (pane.pane_id.clone(), row(tab.number, name))
                        })
                })
                .collect()
            }
            HerdrKind::Herdr2 => {
                let tabs = self.core_space_tabs(space);
                tabs.iter()
                    .enumerate()
                    .filter(|(_, tab)| !tab.protected)
                    .flat_map(|(index, tab)| {
                        tab.panes.iter().enumerate().map(move |(at, id)| {
                            let mut name = self.terminal_name(HerdrKind::Herdr2, id);
                            if name.trim().is_empty() {
                                name = if tab.panes.len() > 1 {
                                    format!("pane {}", at + 1)
                                } else if tab.auto_name {
                                    "shell".to_owned()
                                } else {
                                    tab.label.clone()
                                };
                            }
                            (id.clone(), row(index + 1, name))
                        })
                    })
                    .collect()
            }
        }
    }

    /// The tabs of the connected core's space row `space`: a document
    /// space's, or the connected `space-<ms>` session's own.
    pub(in crate::shell) fn core_space_tabs(&self, space: &str) -> Vec<TabInfo> {
        if let Some(doc) = self.doc_space(space) {
            return doc.tabs;
        }
        let served = self.terminal.core.as_ref().map(|core| core.name());
        match split_space_identity(space) {
            (session, None) if Some(session) == served => self.core_tabs(),
            _ => Vec::new(),
        }
    }

    /// A space row menu's Close Terminal…: only with two terminals or more,
    /// since one alone is Close Space.
    pub(crate) fn space_terminals_item(
        &self,
        menu: &LongPressMenu,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !matches!(menu.row, PressedRow::Space { .. }) || self.input_modal() {
            return None;
        }
        let rows = self.space_terminals(&menu.shown);
        if rows.len() < 2 {
            return None;
        }
        let (shown, at) = (self.close_shown(), menu.at);
        Some(
            item("sidebar-space-terminals", "Close Terminal…", None)
                .children(crate::qa_ax::mark(
                    crate::qa_ax::ids::SIDEBAR_SPACE_TERMINALS,
                    "Close terminal",
                ))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.shell.sidebar.long_press = None;
                    this.shell.close.picker = Some(Picker {
                        shown: shown.clone(),
                        rows: rows.clone(),
                        at,
                    });
                    cx.notify();
                }))
                .into_any_element(),
        )
    }

    /// The open list of a space's terminals, over everything.
    pub(crate) fn render_close_picker(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let stale = self
            .shell
            .close
            .picker
            .as_ref()
            .is_some_and(|picker| picker.shown != self.close_shown());
        if stale || !self.terminal.open || self.input_modal() {
            self.shell.close.picker = None;
        }
        let picker = self.shell.close.picker.clone()?;
        let at = picker.at;
        let list = div()
            .id("close-picker")
            .debug_selector(|| "close-picker".into())
            .role(Role::Menu)
            .aria_label("Close a terminal")
            .w(px(LIST_WIDTH))
            .max_h(px(LIST_MAX_HEIGHT))
            .overflow_y_scroll()
            .py(px(metric::MENU_PADDING))
            .rounded(radius::of(radius::POPOVER))
            .bg(rgb(color::RAISED))
            .text_color(rgb(color::TEXT))
            .shadow(vec![shadow::POPOVER.box_shadow()])
            .occlude()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.shell.close.picker = None;
                cx.notify();
            }))
            .children(picker.rows.into_iter().enumerate().map(|(index, row)| {
                let (id, name) = row;
                let shown = picker.shown.clone();
                div()
                    .id(("close-picker-row", index))
                    .debug_selector(move || format!("close-picker-row-{index}"))
                    .role(Role::MenuItem)
                    .aria_label(format!("Close {name}"))
                    .flex_none()
                    .flex()
                    .items_center()
                    .h(px(metric::MENU_ITEM.max(metric::TOUCH)))
                    .px(px(metric::SIDE))
                    .child(div().min_w_0().truncate().child(name.clone()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.shell.close.picker = None;
                        let asked = this.ask_close_terminal(shown.clone(), &id, &name, Some(at));
                        if let Err(error) = asked {
                            this.terminal.live.status = error.to_string();
                        }
                        cx.notify();
                    }))
            }));
        let layer =
            crate::front_layer::front_layer(list.into_any_element(), self.front_layers.clone());
        Some(
            deferred(anchored().position(at).snap_to_window().child(layer))
                .with_priority(1)
                .into_any_element(),
        )
    }
}

/// A menu row; a disabled one shows why.
fn item(
    id: &'static str,
    label: &'static str,
    reason: Option<&'static str>,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .role(Role::MenuItem)
        .aria_label(label)
        .relative()
        .flex()
        .flex_col()
        .justify_center()
        .min_h(px(metric::MENU_ITEM.max(metric::TOUCH)))
        .px(px(metric::SIDE))
        .text_color(rgb(if reason.is_some() {
            color::DISABLED
        } else {
            color::TEXT
        }))
        .child(label)
        .children(reason.map(|why| {
            div()
                .text_points(text::SMALL)
                .text_color(rgb(color::DISABLED))
                .child(why)
        }))
}

#[cfg(test)]
#[path = "close_items_tests.rs"]
mod tests;
