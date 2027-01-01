//! The AGENTS row's menu (SH1-347): a long press, a secondary click (a
//! trackpad's two-finger tap) and a Control-click open the same menu.
//!
//! The items depend on the row's Herdr: Herdr 1 lists Open, Pin and
//! Rename; Herdr 2 lists Open only, run through the row's own
//! `open_herdr2_row` (Herdr 2 pins are not implemented and its panes are
//! not renamed, `shell/rename/herdr2.rs`).
use super::{AgentIdentity, long_press::AGENT_MENU_WIDTH, view::SidebarTap};
use crate::shell::text_size::TextPoints as _;
use crate::{
    app::Smoke,
    shell::{
        HerdrKind,
        herdr2_frame::sidebar::CoreRow,
        rename::{RenameAnchor, RenameObject},
        style::{color, metric, radius, shadow, text},
    },
};
use gpui::{AnyElement, Context, Pixels, Point, anchored, deferred, div, prelude::*, px, rgb};

/// An open agent menu: the row's identity and tap as drawn, and where the
/// press was (window coordinates).
#[derive(Clone, Debug)]
pub(crate) struct AgentMenu {
    pub(crate) id: AgentIdentity,
    pub(crate) tap: SidebarTap,
    pub(crate) at: Point<Pixels>,
}

/// One item of an agent menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AgentMenuItem {
    Open,
    Pin,
    Unpin,
    Rename,
}

impl AgentMenuItem {
    /// The item's name in `qa.state`.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Pin => "pin",
            Self::Unpin => "unpin",
            Self::Rename => "rename",
        }
    }
}

/// The items an agent row of `kind` lists, in order. Herdr 2 carries out
/// Open only (SH1-347 Q1).
pub(crate) fn agent_menu_items(kind: HerdrKind, pinned: bool) -> Vec<AgentMenuItem> {
    match kind {
        HerdrKind::Herdr1 => vec![
            AgentMenuItem::Open,
            if pinned {
                AgentMenuItem::Unpin
            } else {
                AgentMenuItem::Pin
            },
            AgentMenuItem::Rename,
        ],
        HerdrKind::Herdr2 => vec![AgentMenuItem::Open],
    }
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
    #[cfg(any(
        all(target_os = "ios", any(target_abi = "sim", feature = "device-check")),
        test
    ))]
    pub(crate) fn qa_agent_menu_field(&self) -> serde_json::Value {
        let Some(menu) = &self.shell.sidebar.agent_menu else {
            return serde_json::Value::Null;
        };
        let boot = match &menu.tap {
            SidebarTap::Agent { boot, .. } => boot.as_str(),
            _ => "",
        };
        let pinned = self.shell.sidebar.is_agent_pinned(&menu.id, boot);
        serde_json::json!({
            "kind": match menu.id.kind {
                HerdrKind::Herdr1 => "herdr1",
                HerdrKind::Herdr2 => "herdr2",
            },
            "host": menu.id.host,
            "pane": menu.id.pane,
            "items": agent_menu_items(menu.id.kind, pinned)
                .into_iter()
                .map(AgentMenuItem::name)
                .collect::<Vec<_>>(),
        })
    }

    pub(super) fn render_agent_menu(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.shell.sidebar.agent_menu.clone()?;
        let list = match menu.id.kind {
            HerdrKind::Herdr2 => self.core_agent_menu(&menu, cx),
            HerdrKind::Herdr1 => self.herdr1_agent_menu(&menu, cx)?,
        };
        Some(
            deferred(anchored().position(menu.at).snap_to_window().child(list))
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
            .rounded(px(radius::POPOVER))
            .bg(rgb(color::RAISED))
            .text_color(rgb(color::TEXT))
            .shadow(vec![shadow::POPOVER.box_shadow()])
            .occlude()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.shell.sidebar.agent_menu = None;
                cx.notify();
            }))
            .children(check_part!("menu:agent", none(), None))
    }

    fn open_button() -> gpui::Stateful<gpui::Div> {
        button("sidebar-agent-open", "Open")
            .relative()
            .children(crate::qa_ax::mark(
                crate::qa_ax::ids::SIDEBAR_AGENT_OPEN,
                "Open",
            ))
    }

    /// Herdr 2's menu: Open only.
    fn core_agent_menu(&mut self, menu: &AgentMenu, cx: &mut Context<Self>) -> AnyElement {
        let tap = menu.tap.clone();
        let mut list = Self::agent_menu_list(cx);
        for item in agent_menu_items(HerdrKind::Herdr2, false) {
            if item == AgentMenuItem::Open {
                let tap = tap.clone();
                list = list.child(Self::open_button().on_click(cx.listener(
                    move |this, _, window, cx| {
                        check_tap!(@picked("agent", AgentMenuItem::Open.name()));
                        this.shell.sidebar.agent_menu = None;
                        crate::qa_ax::count("agent_menu_open");
                        window.dismiss_virtual_keyboard();
                        if let Err(error) = this.open_core_agent(&tap, cx) {
                            this.terminal.live.status = error.to_string();
                        }
                        cx.notify();
                    },
                )));
            }
        }
        list.into_any_element()
    }

    /// Herdr 1's menu: Open, Pin or Unpin, Rename…, as before SH1-347.
    fn herdr1_agent_menu(
        &mut self,
        menu: &AgentMenu,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let SidebarTap::Agent {
            boot, generation, ..
        } = &menu.tap
        else {
            return None;
        };
        let pinned = self.shell.sidebar.is_agent_pinned(&menu.id, boot);
        let rename = self.rename_target(RenameObject::Pane(menu.id.pane.clone()));
        let unavailable = rename
            .as_ref()
            .map_or(Some(crate::shell::rename::NOT_CONNECTED), |target| {
                self.rename_unavailable(target)
            });
        let tap = menu.tap.clone();
        let boot = boot.clone();
        let generation = *generation;
        let id = menu.id.clone();
        let mut list = Self::agent_menu_list(cx);
        for item in agent_menu_items(HerdrKind::Herdr1, pinned) {
            list = match item {
                AgentMenuItem::Open => {
                    let tap = tap.clone();
                    list.child(Self::open_button().on_click(cx.listener(
                        move |this, _, window, cx| {
                            check_tap!(@picked("agent", AgentMenuItem::Open.name()));
                            this.shell.sidebar.agent_menu = None;
                            crate::qa_ax::count("agent_menu_open");
                            this.tap_row(tap.clone(), window, cx);
                        },
                    )))
                }
                AgentMenuItem::Pin | AgentMenuItem::Unpin => {
                    let (id, boot) = (id.clone(), boot.clone());
                    list.child(
                        button(
                            "sidebar-agent-pin",
                            if item == AgentMenuItem::Unpin {
                                "Unpin Agent"
                            } else {
                                "Pin Agent"
                            },
                        )
                        .relative()
                        .children(crate::qa_ax::mark(
                            crate::qa_ax::ids::SIDEBAR_AGENT_PIN,
                            "Pin agent",
                        ))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            check_tap!(@picked("agent", item.name()));
                            this.shell.sidebar.agent_menu = None;
                            if let Err(error) =
                                this.toggle_sidebar_agent_pin(id.clone(), &boot, generation, cx)
                            {
                                this.terminal.live.status = error.to_string();
                            }
                            cx.notify();
                        })),
                    )
                }
                AgentMenuItem::Rename => {
                    let rename = rename.clone();
                    list.child(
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
                                check_tap!(@picked("agent", AgentMenuItem::Rename.name()));
                                this.shell.sidebar.agent_menu = None;
                                match rename.clone() {
                                    Some(target) => {
                                        this.begin_rename(target, RenameAnchor::AgentRow)
                                    }
                                    None => {
                                        this.terminal.live.status =
                                            crate::shell::rename::NOT_CONNECTED.into();
                                    }
                                }
                                cx.notify();
                            })),
                    )
                }
            };
        }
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
}
