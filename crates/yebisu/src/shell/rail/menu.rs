use super::{ITEM_GAP, RailItem, RailItemKind, RailTarget, rail_items};
use crate::shell::menu_hover::MenuHover as _;
use crate::shell::text_size::TextPoints as _;
use crate::{
    app::Smoke,
    board::{Target, snapshot},
    layout::{RAIL_WIDTH, SidebarSide},
    shell::{
        HerdrKind,
        herdr2_frame::sidebar::CoreRow,
        host_menus::{HostMenuItem, MenuItemId, MenuScope},
        rename::RenameAnchor,
        sidebar_status::SidebarStatus,
        style::{color, metric, radius, shadow, weight},
    },
};
use gpui::{
    AnyElement, Bounds, Context, DispatchPhase, HitboxBehavior, LongPressEvent, MouseDownEvent,
    Pixels, Point, Role, TouchPhase, Window, anchored, canvas, deferred, div, point, prelude::*,
    px, rgb,
};
use sheprd_commands::Command;
use std::time::Duration;

#[cfg(test)]
#[path = "../rail_tests/menu.rs"]
mod tests;

const MENU_WIDTH: f32 = 240.0; // canvas.json:274, note "railmenu".
const COUNT_SIZE: f32 = 10.0; // canvas.json:274, note "railmenu".

#[derive(Clone, Debug)]
pub(super) struct RailMenu {
    item: RailItem,
    at: Point<Pixels>,
    tab_target: Option<RailTarget>,
    needs: usize,
    /// The core or daemon that listed the agent when the menu opened.
    epoch: String,
}

#[derive(Clone, Copy)]
enum Action {
    Open,
    NewTab,
    Detach,
    LeaveDemo,
    Pin {
        was_pinned: bool,
    },
    /// Issue #143: the menu stays open and its header becomes the field.
    Rename,
}

impl Action {
    fn name(self) -> &'static str {
        match self {
            Self::Open => "rail-menu-open",
            Self::NewTab => "rail-menu-new-tab",
            Self::Detach => "rail-menu-detach",
            Self::LeaveDemo => "rail-menu-leave-demo",
            Self::Pin { .. } => "rail-menu-pin",
            Self::Rename => "rail-menu-rename",
        }
    }

    fn label(self, item: &RailItem) -> String {
        match self {
            Self::Open => "Open".into(),
            Self::NewTab => "New tab".into(),
            Self::Detach => format!("Detach {}", item.name),
            Self::LeaveDemo => crate::shell::demo::LEAVE.into(),
            Self::Pin { was_pinned: true } => "Unpin Agent".into(),
            Self::Pin { was_pinned: false } => "Pin Agent".into(),
            Self::Rename => "Rename…".into(),
        }
    }
}

impl Smoke {
    pub(super) fn open_rail_target(
        &mut self,
        target: &RailTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.dismiss_virtual_keyboard();
        self.dismiss_rail_menu();
        let result = match target {
            RailTarget::Host(host) => {
                self.select_host(host);
                return;
            }
            RailTarget::Space {
                host,
                kind,
                workspace_id,
                boot,
                generation,
            } => match kind {
                HerdrKind::Herdr1 => self.navigate_board(
                    host,
                    Target::Space(workspace_id.clone()),
                    boot,
                    *generation,
                ),
                HerdrKind::Herdr2 => self.open_herdr2_row(
                    host,
                    boot,
                    *generation,
                    CoreRow::Space(workspace_id.clone()),
                    cx,
                ),
            },
            RailTarget::Agent {
                id,
                boot,
                generation,
                ..
            } => match id.kind {
                HerdrKind::Herdr1 => {
                    self.navigate_board(&id.host, Target::Agent(id.pane.clone()), boot, *generation)
                }
                HerdrKind::Herdr2 => self.open_herdr2_row(
                    &id.host,
                    boot,
                    *generation,
                    CoreRow::Agent(id.pane.clone()),
                    cx,
                ),
            },
        };
        if let Err(error) = result {
            self.terminal.live.status = error.to_string();
        }
    }

    pub(crate) fn dismiss_rail_menu(&mut self) {
        self.shell.rail.menu = None;
        self.shell.rail.menu_generation = self.shell.rail.menu_generation.wrapping_add(1);
    }

    pub(super) fn render_rail_menu(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.shell.rail.menu.clone()?;
        if self.input_modal() {
            self.dismiss_rail_menu();
            return None;
        }

        let extra = match &menu.item.target {
            RailTarget::Host(host) if crate::shell::demo::is(host) => Some(Action::LeaveDemo),
            RailTarget::Host(_) => Some(Action::Detach),
            RailTarget::Space { .. } => None,
            RailTarget::Agent { id, boot, .. } => Some(Action::Pin {
                was_pinned: self.shell.sidebar.is_agent_pinned(id, boot),
            }),
        };
        let rename = self.rail_rename_target(&menu.item);
        let renaming = rename.as_ref().is_some_and(|target| {
            self.shell
                .rename
                .editing(RenameAnchor::RailHeader, &target.object)
        });
        let actions = [Action::Open, Action::NewTab]
            .into_iter()
            .chain(extra)
            .chain(rename.is_some().then_some(Action::Rename));
        let header_name = match &rename {
            Some(target) => self.renamable(
                div().min_w_0().truncate().font_weight(weight::SEMIBOLD),
                &target.boot,
                RenameAnchor::RailHeader,
                target.object.clone(),
                menu.item.name.clone(),
            ),
            None => div()
                .min_w_0()
                .truncate()
                .font_weight(weight::SEMIBOLD)
                .child(menu.item.name.clone()),
        };
        let panel = div()
            .id("rail-row-menu")
            .debug_selector(|| "rail-row-menu".to_owned())
            .role(Role::Menu)
            .w(px(MENU_WIDTH))
            .rounded(radius::of(radius::POPOVER))
            .py(px(metric::MENU_PADDING))
            .bg(rgb(color::RAISED))
            .shadow(vec![shadow::POPOVER.box_shadow()])
            .occlude()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(metric::INLINE_GAP))
                    .h(px(metric::TOUCH))
                    .px(px(metric::INSET))
                    .child(header_name)
                    .when(menu.needs > 0, |header| {
                        header.child(
                            div()
                                .flex_none()
                                .text_points(COUNT_SIZE)
                                .text_color(rgb(color::YELLOW))
                                .child(format!("{} needs you", menu.needs)),
                        )
                    }),
            )
            .children(actions.map(|action| {
                let reason = self.rail_action_unavailable(action, &menu);
                let label = action.label(&menu.item);
                div()
                    .id(action.name())
                    .debug_selector(move || action.name().to_owned())
                    .role(Role::MenuItem)
                    .aria_label(label.clone())
                    .h(px(metric::TOUCH))
                    .px(px(metric::INSET))
                    .flex()
                    .flex_col()
                    .justify_center()
                    // While the header is the field, the items below wait.
                    .text_color(rgb(if reason.is_some() || renaming {
                        color::DISABLED
                    } else {
                        color::TEXT
                    }))
                    .child(div().truncate().child(label))
                    .when(matches!(action, Action::Rename), |row| {
                        row.children(crate::qa_ax::mark(
                            crate::qa_ax::ids::RAIL_MENU_RENAME,
                            "Rename",
                        ))
                    })
                    .when_some(reason, |row, reason| {
                        row.a11y_synthetic_children(|builder| builder.parent_node().set_disabled())
                            .child(
                                div()
                                    .text_points(crate::shell::style::text::SMALL)
                                    .child(reason),
                            )
                    })
                    .menu_hover(reason.is_none() && !renaming)
                    .when(reason.is_none() && !renaming, |row| {
                        row.on_click(cx.listener(move |this, _, window, cx| {
                            if let Err(error) = this.pick_rail_action(action, window, cx) {
                                this.terminal.live.status = error.to_string();
                            }
                            cx.notify();
                        }))
                    })
            }));
        Some(
            div()
                .absolute()
                .child(rail_menu_backdrop(cx))
                .child(
                    deferred(anchored().position(menu.at).snap_to_window().child(panel))
                        .with_priority(1),
                )
                .into_any_element(),
        )
    }

    fn rail_action_unavailable(&self, action: Action, menu: &RailMenu) -> Option<&'static str> {
        let item = &menu.item;
        match action {
            Action::Open => None,
            Action::NewTab if !item.connected => Some("Not connected"),
            Action::NewTab if menu.tab_target.is_none() => Some("No space selected"),
            Action::NewTab if item.herdr == HerdrKind::Herdr2 => self.rail_herdr2_tab(menu).err(),
            Action::NewTab => None,
            Action::Pin { .. } | Action::LeaveDemo => None,
            Action::Rename => {
                let target = self.rail_rename_target(item)?;
                self.rename_unavailable(&target)
            }
            Action::Detach => {
                let RailTarget::Host(host) = &item.target else {
                    return Some("Select a host");
                };
                let state = self.menu_chrome_state();
                crate::shell::host_menus::host_long_press_for(
                    &state,
                    host,
                    &self.current_menu_scope(),
                )
                .into_iter()
                .find(|entry| entry.item == MenuItemId::Host(HostMenuItem::Detach))
                .and_then(|entry| entry.reason)
            }
        }
    }

    /// Where New tab of a Herdr 2 row opens: in the row's space of the
    /// shared layout, or, for the open host's own row, where the user is.
    fn rail_herdr2_tab(&self, menu: &RailMenu) -> Result<Option<MenuScope>, &'static str> {
        let scope = match &menu.item.target {
            RailTarget::Host(host) => {
                let open = self.terminal.core_mode && *host == self.terminal.reconnect.target;
                return if open {
                    Ok(None)
                } else {
                    Err("Select this host first")
                };
            }
            _ => match &menu.tab_target {
                Some(RailTarget::Space {
                    host, workspace_id, ..
                }) => MenuScope {
                    host: host.clone(),
                    space: Some(workspace_id.clone()),
                },
                _ => return Err("No space selected"),
            },
        };
        if scope.host != self.terminal.reconnect.target {
            return Err("Select this host first");
        }
        if !self.terminal.core_mode || !self.shown_space_exists(&scope) {
            return Err("Open this space first");
        }
        Ok(Some(scope))
    }

    fn new_rail_menu(&self, item: &RailItem, at: Point<Pixels>) -> RailMenu {
        let needs = match &item.target {
            RailTarget::Host(host) => self.rail_host_needs(host),
            RailTarget::Space { .. } => item.needs,
            RailTarget::Agent { .. } => usize::from(item.status == Some(SidebarStatus::NeedsYou)),
        };
        RailMenu {
            item: item.clone(),
            at,
            tab_target: self.rail_tab_target(item),
            needs,
            epoch: match &item.target {
                RailTarget::Agent { id, .. } => self.agent_epoch(id),
                _ => String::new(),
            },
        }
    }

    /// Opens the menu of `item` beside the rail, level with the press.
    pub(super) fn open_rail_menu(
        &mut self,
        item: &RailItem,
        press: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.input_modal() {
            return;
        }
        self.dismiss_rail_menu();
        let x = match self.look.sidebar_side {
            SidebarSide::Left => px(RAIL_WIDTH + ITEM_GAP),
            // Beside the rail; snapping alone would cover it.
            SidebarSide::Right => {
                window.viewport_size().width - px(RAIL_WIDTH + ITEM_GAP + MENU_WIDTH)
            }
        };
        let at = point(x, press.y);
        self.shell.rail.menu = Some(self.new_rail_menu(item, at));
        cx.notify();
    }

    fn rail_tab_target(&self, item: &RailItem) -> Option<RailTarget> {
        let host = match &item.target {
            RailTarget::Host(host) => host,
            RailTarget::Space { .. } => return Some(item.target.clone()),
            RailTarget::Agent {
                id,
                workspace_id,
                boot,
                generation,
            } => {
                return Some(RailTarget::Space {
                    host: id.host.clone(),
                    kind: id.kind,
                    workspace_id: workspace_id.clone()?,
                    boot: boot.clone(),
                    generation: *generation,
                });
            }
        };
        let terminal = self.rail_terminal(host)?;
        let workspace_id = snapshot(&terminal.live)?.focused_workspace_id.clone()?;
        Some(RailTarget::Space {
            host: host.clone(),
            kind: terminal.herdr_kind(),
            workspace_id,
            boot: item.boot.clone(),
            generation: item.generation,
        })
    }

    fn pick_rail_action(
        &mut self,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> crate::Result<()> {
        if matches!(action, Action::Rename) {
            // The menu stays open: its header is where the field goes (the
            // rail is too narrow for it).
            let menu = self
                .shell
                .rail
                .menu
                .clone()
                .ok_or(crate::Error::NativeMenu("no rail row menu"))?;
            if let Some(reason) = self.rail_action_unavailable(action, &menu) {
                return Err(crate::Error::NativeMenu(reason));
            }
            let target = self
                .rail_rename_target(&menu.item)
                .ok_or(crate::Error::NativeMenu("menu target changed"))?;
            self.begin_rename(target, RenameAnchor::RailHeader);
            return Ok(());
        }
        let menu = self
            .shell
            .rail
            .menu
            .take()
            .ok_or(crate::Error::NativeMenu("no rail row menu"))?;
        let item = &menu.item;
        let current_rows = if item.kind == RailItemKind::Agent {
            self.rail_agent_items()
        } else {
            rail_items(&self.rail_hosts(), &self.setup)
        };
        if self.input_modal()
            || !current_rows.iter().any(|row| {
                row.target == item.target
                    && row.boot == item.boot
                    && row.generation == item.generation
                    && row.herdr == item.herdr
            })
        {
            return Err(crate::Error::NativeMenu("menu target changed"));
        }
        if let Some(reason) = self.rail_action_unavailable(action, &menu) {
            return Err(crate::Error::NativeMenu(reason));
        }
        match action {
            Action::Open => self.open_rail_target(&item.target, window, cx),
            Action::NewTab if item.herdr == HerdrKind::Herdr2 => {
                match self
                    .rail_herdr2_tab(&menu)
                    .map_err(crate::Error::NativeMenu)?
                {
                    Some(shown) => self.start_tab_in(&shown, Vec::new())?,
                    None => self.run_action(Command::Tab)?,
                }
            }
            Action::NewTab => {
                let Some(RailTarget::Space {
                    host,
                    kind: HerdrKind::Herdr1,
                    workspace_id,
                    boot,
                    generation,
                }) = menu.tab_target
                else {
                    return Err(crate::Error::NativeMenu("no space was shown"));
                };
                self.new_rail_tab(host, workspace_id, boot, generation, window, cx)?;
            }
            Action::Detach => {
                let RailTarget::Host(host) = &item.target else {
                    return Err(crate::Error::NativeMenu("no host was shown"));
                };
                self.run_menu_item(
                    MenuItemId::Host(HostMenuItem::Detach),
                    &MenuScope {
                        host: host.clone(),
                        space: None,
                    },
                    window,
                    cx,
                )?;
            }
            Action::Rename => {}
            Action::LeaveDemo => self.leave_demo(window, cx),
            Action::Pin { was_pinned } => {
                let RailTarget::Agent {
                    id,
                    boot,
                    generation,
                    ..
                } = &item.target
                else {
                    return Err(crate::Error::NativeMenu("no agent was shown"));
                };
                if self.agent_epoch(id) != menu.epoch {
                    return Err(crate::Error::NativeMenu("Agent changed; reopen the menu"));
                }
                if self.shell.sidebar.is_agent_pinned(id, boot) != was_pinned {
                    return Err(crate::Error::NativeMenu(
                        "Agent pin changed; reopen the menu",
                    ));
                }
                self.toggle_sidebar_agent_pin(id.clone(), boot, *generation, cx)?;
            }
        }
        Ok(())
    }

    fn new_rail_tab(
        &mut self,
        host: String,
        workspace: String,
        boot: String,
        generation: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> crate::Result<()> {
        let focused = |this: &Self, workspace: &str| {
            snapshot(&this.terminal.live)
                .is_some_and(|shown| shown.focused_workspace_id.as_deref() == Some(workspace))
        };
        if self.terminal.reconnect.target == host && focused(self, &workspace) {
            return self.run_action(Command::Tab);
        }
        self.navigate_board(&host, Target::Space(workspace.clone()), &boot, generation)?;
        let started = self
            .terminal
            .navigating
            .as_ref()
            .ok_or(crate::Error::NativeMenu("no rail navigation"))?
            .request
            .clone();
        let serial = self.shell.rail.menu_generation;
        let timer = cx.background_executor().clone();
        cx.spawn_in(window, async move |entity, cx| {
            // Wait for this navigation's projected focus before creating in it.
            // Another rail action, target or connection supersedes the request.
            for _ in 0..100 {
                let waiting = entity.update_in(cx, |this, _, cx| {
                    let terminal = &this.terminal;
                    if this.shell.rail.menu_generation != serial
                        || terminal.reconnect.target != host
                        || terminal.link.generation != generation
                        || !terminal.live.connected
                        || !snapshot(&terminal.live).is_some_and(|shown| shown.boot_id == boot)
                        || this.input_modal()
                    {
                        return false;
                    }
                    if let Some(navigation) = &terminal.navigating {
                        return navigation.request == started;
                    }
                    if terminal.live.failed_request.as_ref() != Some(&started)
                        && focused(this, &workspace)
                    {
                        if let Err(error) = this.run_action(Command::Tab) {
                            this.terminal.live.status = error.to_string();
                        }
                        cx.notify();
                    }
                    false
                });
                if !matches!(waiting, Ok(true)) {
                    return;
                }
                timer.timer(Duration::from_millis(50)).await;
            }
        })
        .detach();
        Ok(())
    }
}

fn rail_menu_backdrop(cx: &mut Context<Smoke>) -> impl IntoElement {
    let entity = cx.entity().downgrade();
    // Deferred draws escape the rail bounds. Insert the hitbox behind the
    // panel and in front of the terminal and other ordinary frame children.
    deferred(canvas(
        |_, window, _| {
            window.insert_hitbox(
                Bounds {
                    origin: Point::default(),
                    size: window.viewport_size(),
                },
                HitboxBehavior::BlockMouse,
            )
        },
        move |_, hitbox, window, _| {
            let entity = entity.clone();
            window.on_mouse_event(move |_: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && hitbox.is_hovered(window) {
                    let _ = entity.update(cx, |this, cx| {
                        this.dismiss_rail_menu();
                        cx.notify();
                    });
                    window.prevent_default();
                    cx.stop_propagation();
                }
            });
        },
    ))
}

pub(super) fn long_press_layer(item: RailItem, cx: &mut Context<Smoke>) -> impl IntoElement {
    let entity = cx.entity().downgrade();
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, _| {
            let item = item.clone();
            let entity = entity.clone();
            window.on_mouse_event(move |event: &LongPressEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble
                    || event.phase != TouchPhase::Started
                    || window.default_prevented()
                    || !hitbox.is_hovered_at(event.start_position, window)
                {
                    return;
                }
                let _ = entity.update(cx, |this, cx| {
                    this.open_rail_menu(&item, event.start_position, window, cx);
                });
                window.prevent_default();
                cx.stop_propagation();
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}
