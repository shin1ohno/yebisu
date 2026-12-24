//! The AGENTS row's menu (SH1-347): a long press, a secondary click (a
//! trackpad's two-finger tap) and a Control-click open the same menu.
//!
//! Both Herdrs list Open, Pin, the read mark, Mute Alerts and Send Esc: every action of a
//! row's swipe is here too (docs/parity.md). Rename is Herdr 1's only; Herdr
//! 2's panes are not renamed (`shell/rename/herdr2.rs`), and its Open runs
//! through the row's own `open_herdr2_row`.
use super::{
    AgentIdentity,
    long_press::{AGENT_MENU_WIDTH, beside},
    view::SidebarTap,
};
use crate::shell::menu_hover::MenuHover as _;
use crate::shell::text_size::TextPoints as _;
use crate::{
    app::Smoke,
    shell::{
        HerdrKind,
        herdr2_frame::sidebar::CoreRow,
        inbox::actions::AgentTarget,
        rename::{RenameAnchor, RenameObject},
        style::{color, metric, radius, shadow, text},
    },
};
use gpui::{AnyElement, Context, Pixels, Point, deferred, div, prelude::*, px, rgb};
use yebisu_parity::inbox::Action;

/// An open agent menu: the row's identity and tap as drawn, and where the
/// press was (window coordinates).
#[derive(Clone, Debug)]
pub(crate) struct AgentMenu {
    pub(crate) id: AgentIdentity,
    pub(crate) tap: SidebarTap,
    pub(crate) at: Point<Pixels>,
    /// `AgentTarget::epoch` of the drawn row.
    pub(crate) epoch: String,
}

/// One item of an agent menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AgentMenuItem {
    Open,
    Pin,
    Unpin,
    Rename,
    MarkRead,
    MarkUnread,
    Mute,
    Unmute,
    SendEsc,
}

/// The read mark's item for a row: none when nothing has finished yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReadItem {
    Read,
    Unread,
    None,
}

impl AgentMenuItem {
    /// The item's name in `qa.state`.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Pin => "pin",
            Self::Unpin => "unpin",
            Self::Rename => "rename",
            Self::MarkRead => "mark-read",
            Self::MarkUnread => "mark-unread",
            Self::Mute => "mute",
            Self::Unmute => "unmute",
            Self::SendEsc => "send-esc",
        }
    }
}

/// The items an agent row of `kind` lists, in order.
pub(crate) fn agent_menu_items(
    kind: HerdrKind,
    pinned: bool,
    read: ReadItem,
    muted: bool,
) -> Vec<AgentMenuItem> {
    let pin = if pinned {
        AgentMenuItem::Unpin
    } else {
        AgentMenuItem::Pin
    };
    let read = match read {
        ReadItem::Read => Some(AgentMenuItem::MarkRead),
        ReadItem::Unread => Some(AgentMenuItem::MarkUnread),
        ReadItem::None => None,
    };
    [AgentMenuItem::Open, pin]
        .into_iter()
        .chain((kind == HerdrKind::Herdr1).then_some(AgentMenuItem::Rename))
        .chain(read)
        .chain([
            if muted {
                AgentMenuItem::Unmute
            } else {
                AgentMenuItem::Mute
            },
            AgentMenuItem::SendEsc,
        ])
        .collect()
}

fn button(id: &'static str, label: &'static str) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .role(gpui::Role::Button)
        .aria_label(label)
        .flex()
        .items_center()
        .h(px(metric::MENU_ITEM))
        .px(px(metric::SIDE))
        .menu_hover(true)
        .child(label)
}

impl Smoke {
    /// Opens `menu` at `at`, closing a host or space row's menu. Opening
    /// changes nothing else: no focus, pin, rename or terminal input.
    pub(super) fn open_agent_menu(&mut self, menu: AgentMenu, at: Point<Pixels>) {
        self.shell.sidebar.long_press = None;
        self.shell.sidebar.agent_menu = Some(AgentMenu { at, ..menu });
    }

    /// A secondary click or a Control-click on an AGENTS row opens its menu
    /// at the pointer, as a long press does (SH1-347).
    pub(super) fn secondary_agent_press(&mut self, menu: AgentMenu, at: Point<Pixels>) {
        crate::qa_ax::count("agent_menu_secondary");
        self.open_agent_menu(menu, at);
    }

    /// Open on a Herdr 2 row: the drawn host, boot, generation and
    /// `session\0address` go to the row's own route, which checks them.
    pub(super) fn open_core_agent(
        &mut self,
        tap: &SidebarTap,
        cx: &mut Context<Self>,
    ) -> crate::Result<()> {
        let SidebarTap::Agent {
            host,
            pane,
            boot,
            generation,
        } = tap
        else {
            return Err(crate::Error::NativeMenu("menu target changed"));
        };
        self.open_herdr2_row(host, boot, *generation, CoreRow::Agent(pane.clone()), cx)
    }

    /// `qa.state`'s `agent_menu`: the open menu's row and items, or null.
    #[cfg(any(all(target_os = "ios", target_abi = "sim"), test))]
    pub(crate) fn qa_agent_menu_field(&self) -> serde_json::Value {
        let Some(menu) = &self.shell.sidebar.agent_menu else {
            return serde_json::Value::Null;
        };
        let boot = match &menu.tap {
            SidebarTap::Agent { boot, .. } => boot.as_str(),
            _ => "",
        };
        let items = self.agent_items(&menu.id, boot);
        serde_json::json!({
            "kind": match menu.id.kind {
                HerdrKind::Herdr1 => "herdr1",
                HerdrKind::Herdr2 => "herdr2",
            },
            "host": menu.id.host,
            "pane": menu.id.pane,
            "items": items
                .into_iter()
                .map(AgentMenuItem::name)
                .collect::<Vec<_>>(),
        })
    }

    fn agent_items(&self, id: &AgentIdentity, boot: &str) -> Vec<AgentMenuItem> {
        let read = if self.inbox_row(id).is_some_and(|row| row.unread) {
            ReadItem::Read
        } else if self.can_mark_unread(id) {
            ReadItem::Unread
        } else {
            ReadItem::None
        };
        let pinned = self.shell.sidebar.is_agent_pinned(id, boot);
        let muted = self.shell.sidebar.is_agent_muted(id, boot);
        agent_menu_items(id.kind, pinned, read, muted)
    }

    pub(super) fn render_agent_menu(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.shell.sidebar.agent_menu.clone()?;
        let list = self.agent_menu_panel(&menu, cx)?;
        Some(
            deferred(beside(self.shell.sidebar.pressed, menu.at).child(list))
                .with_priority(1)
                .into_any_element(),
        )
    }

    fn agent_menu_list(cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        div()
            .id("sidebar-agent-menu")
            .debug_selector(|| "sidebar-agent-menu".to_owned())
            .w(px(AGENT_MENU_WIDTH))
            .py(px(metric::MENU_PADDING))
            .rounded(radius::of(radius::POPOVER))
            .bg(rgb(color::RAISED))
            .text_color(rgb(color::TEXT))
            .shadow(vec![shadow::POPOVER.box_shadow()])
            .occlude()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.shell.sidebar.agent_menu = None;
                cx.notify();
            }))
    }

    fn open_button() -> gpui::Stateful<gpui::Div> {
        button("sidebar-agent-open", "Open")
            .relative()
            .children(crate::qa_ax::mark(
                crate::qa_ax::ids::SIDEBAR_AGENT_OPEN,
                "Open",
            ))
    }

    fn agent_menu_panel(&mut self, menu: &AgentMenu, cx: &mut Context<Self>) -> Option<AnyElement> {
        let SidebarTap::Agent {
            boot, generation, ..
        } = &menu.tap
        else {
            return None;
        };
        let items = self.agent_items(&menu.id, boot);
        let rename = (menu.id.kind == HerdrKind::Herdr1)
            .then(|| self.rename_target(RenameObject::Pane(menu.id.pane.clone())))
            .flatten();
        let unavailable = items.contains(&AgentMenuItem::Rename).then(|| {
            rename
                .as_ref()
                .map_or(Some(crate::shell::rename::NOT_CONNECTED), |target| {
                    self.rename_unavailable(target)
                })
        });
        let unavailable = unavailable.flatten();
        let target = AgentTarget {
            id: menu.id.clone(),
            boot: boot.clone(),
            generation: *generation,
            epoch: menu.epoch.clone(),
        };
        let mut list = Self::agent_menu_list(cx);
        for item in items {
            let mut act = |action| Self::action_button(item, target.clone(), action, cx);
            list = list.child(match item {
                AgentMenuItem::Open => Self::agent_open_button(menu, cx),
                AgentMenuItem::Pin => act(Some(Action::Pin)),
                AgentMenuItem::Unpin => act(Some(Action::Unpin)),
                AgentMenuItem::MarkRead => act(Some(Action::MarkRead)),
                AgentMenuItem::MarkUnread => act(None),
                AgentMenuItem::SendEsc => act(Some(Action::SendEsc)),
                AgentMenuItem::Mute | AgentMenuItem::Unmute => {
                    Self::mute_button(item, target.clone(), cx)
                }
                AgentMenuItem::Rename => {
                    let rename = rename.clone();
                    button("sidebar-agent-rename", "Rename…")
                        .text_color(rgb(if unavailable.is_some() {
                            color::DISABLED
                        } else {
                            color::TEXT
                        }))
                        .children(crate::qa_ax::mark(
                            crate::qa_ax::ids::SIDEBAR_AGENT_RENAME,
                            "Rename agent",
                        ))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.shell.sidebar.agent_menu = None;
                            match rename.clone() {
                                Some(target) => this.begin_rename(target, RenameAnchor::AgentRow),
                                None => {
                                    this.terminal.live.status =
                                        crate::shell::rename::NOT_CONNECTED.into();
                                }
                            }
                            cx.notify();
                        }))
                }
            });
        }
        let list = list.child(self.agent_close_item(menu, cx));
        let list = list.children(unavailable.map(|why| {
            div()
                .px(px(metric::SIDE))
                .pb(px(metric::MENU_PADDING))
                .text_points(text::SECONDARY)
                .text_color(rgb(color::DISABLED))
                .child(why)
        }));
        Some(list.into_any_element())
    }

    fn agent_open_button(menu: &AgentMenu, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let (tap, kind) = (menu.tap.clone(), menu.id.kind);
        Self::open_button().on_click(cx.listener(move |this, _, window, cx| {
            this.shell.sidebar.agent_menu = None;
            crate::qa_ax::count("agent_menu_open");
            match kind {
                HerdrKind::Herdr1 => {
                    this.tap_row(tap.clone(), window, cx);
                    if this.terminal.navigating.is_some() {
                        this.close_list_over_terminal();
                    }
                }
                HerdrKind::Herdr2 => {
                    window.dismiss_virtual_keyboard();
                    match this.open_core_agent(&tap, cx) {
                        Ok(()) => this.close_list_over_terminal(),
                        Err(error) => this.terminal.live.status = error.to_string(),
                    }
                    cx.notify();
                }
            }
        }))
    }

    /// Turns this agent's alerts off or on; its row stays as it is.
    fn mute_button(
        item: AgentMenuItem,
        target: AgentTarget,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let label = if item == AgentMenuItem::Unmute {
            "Unmute Alerts"
        } else {
            "Mute Alerts"
        };
        button("sidebar-agent-mute", label)
            .relative()
            .children(crate::qa_ax::mark(
                crate::qa_ax::ids::SIDEBAR_AGENT_MUTE,
                label,
            ))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.shell.sidebar.agent_menu = None;
                if let Err(error) = this.mute_agent(&target, item == AgentMenuItem::Mute, cx) {
                    this.terminal.live.status = error.to_string();
                }
                cx.notify();
            }))
    }

    /// An item that does what a swipe of the row does; `None` marks unread,
    /// which no swipe does.
    fn action_button(
        item: AgentMenuItem,
        target: AgentTarget,
        action: Option<Action>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        use crate::qa_ax::ids;
        let (id, label, qa) = match item {
            AgentMenuItem::Unpin => (
                "sidebar-agent-pin",
                "Unpin Agent",
                crate::qa_ax::mark(ids::SIDEBAR_AGENT_PIN, "Unpin Agent"),
            ),
            AgentMenuItem::MarkRead => (
                "sidebar-agent-read",
                "Mark Read",
                crate::qa_ax::mark(ids::SIDEBAR_AGENT_READ, "Mark Read"),
            ),
            AgentMenuItem::MarkUnread => (
                "sidebar-agent-read",
                "Mark Unread",
                crate::qa_ax::mark(ids::SIDEBAR_AGENT_READ, "Mark Unread"),
            ),
            AgentMenuItem::SendEsc => (
                "sidebar-agent-esc",
                "Send Esc",
                crate::qa_ax::mark(ids::SIDEBAR_AGENT_ESC, "Send Esc"),
            ),
            _ => (
                "sidebar-agent-pin",
                "Pin Agent",
                crate::qa_ax::mark(ids::SIDEBAR_AGENT_PIN, "Pin Agent"),
            ),
        };
        button(id, label)
            .relative()
            .children(qa)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.shell.sidebar.agent_menu = None;
                let done = match action {
                    Some(action) => this.run_agent_action(&target, action, cx),
                    None => this.mark_agent_unread(&target, cx),
                };
                if let Err(error) = done {
                    this.terminal.live.status = error.to_string();
                }
                cx.notify();
            }))
    }
}
