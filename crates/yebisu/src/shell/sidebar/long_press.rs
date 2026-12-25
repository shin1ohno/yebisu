//! Long press of a sidebar host or space row (plan v2 7.11, Q8): the Host
//! or Space menu's items for that row. Owner: L3 (the gesture and the
//! menu); the items, their reasons and their run are L6's `host_menus`.
//!
//! The menu remembers the row it was shown for (review S4): an item runs
//! only on that row's host and space, and a row other than the selected
//! host or the focused space lists its items disabled, with the reason.
use super::agent_menu::AgentMenu;
use crate::shell::menu_hover::MenuHover as _;
use crate::shell::text_size::TextPoints as _;
use crate::{
    app::Smoke,
    shell::{
        host_menus::{self, MenuEntry, MenuItemId, MenuScope, SpaceMenuItem},
        style::{color, metric, radius, text},
    },
};
use gpui::{
    Anchor, Anchored, AnyElement, Bounds, Context, DispatchPhase, HitboxBehavior, LongPressEvent,
    MouseDownEvent, Pixels, Point, TouchPhase, Window, anchored, canvas, deferred, div, point,
    prelude::*, px, rgb, size,
};

const MENU_WIDTH: f32 = 280.;
const ITEM_HEIGHT: f32 = 44.;

/// The row a long press landed on, with what its menu needs to name it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PressedRow {
    Host(String),
    Space {
        host: String,
        id: String,
        name: String,
    },
    /// A port forward's row (issue 140): Open and Stop, or Dismiss.
    Forward {
        host: String,
        remote: u16,
    },
}

/// An open long-press menu: the row, the target it was shown for, its
/// items, and where the press was (window coordinates).
#[derive(Clone, Debug)]
pub(crate) struct LongPressMenu {
    pub(crate) row: PressedRow,
    pub(crate) shown: MenuScope,
    pub(crate) entries: Vec<MenuEntry>,
    pub(crate) at: Point<Pixels>,
}

impl Smoke {
    /// Opens the long-press menu of `row`.
    pub(crate) fn sidebar_long_press(&mut self, row: PressedRow, at: Point<Pixels>) {
        self.shell.sidebar.agent_menu = None;
        self.shell.sidebar.close_confirm = None;
        let state = self.menu_chrome_state();
        let current = self.current_menu_scope();
        let (shown, entries) = match &row {
            PressedRow::Host(host) => (
                MenuScope {
                    host: host.clone(),
                    space: None,
                },
                host_menus::host_long_press_for(&state, host, &current),
            ),
            PressedRow::Space { host, id, .. } => {
                let shown = MenuScope {
                    host: host.clone(),
                    space: Some(id.clone()),
                };
                let mut entries = host_menus::space_long_press_for(&state, &shown, &current);
                // A Herdr 2 row that is no document space (a `space-<ms>`
                // session's, or `default`'s own) cannot be renamed; only
                // the connected `space-<ms>` row closes (#249).
                if self.terminal.core_mode
                    && shown.host == current.host
                    && !self.shown_space_exists(&shown)
                {
                    let close = self.named_close_unavailable(&shown);
                    host_menus::refuse_document_items(&mut entries, &state, close);
                }
                (shown, entries)
            }
            PressedRow::Forward { host, .. } => (
                MenuScope {
                    host: host.clone(),
                    space: None,
                },
                Vec::new(),
            ),
        };
        self.shell.sidebar.long_press = Some(LongPressMenu {
            row,
            shown,
            entries,
            at,
        });
    }

    /// Runs `item` from the open long-press menu and closes it. A disabled
    /// item, or a target that changed since the press, is refused.
    pub(crate) fn pick_long_press(
        &mut self,
        item: MenuItemId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> crate::Result<()> {
        let menu = self
            .shell
            .sidebar
            .long_press
            .take()
            .ok_or(crate::Error::NativeMenu("no long-press menu"))?;
        if !menu.entries.iter().any(|e| e.item == item && e.enabled) {
            return Err(crate::Error::NativeMenu("menu item unavailable"));
        }
        if item == MenuItemId::Space(SpaceMenuItem::Close) {
            // Close Space (#231) closes the pressed row's space, which may
            // be any space of the selected host, as Rename does.
            let current = self.current_menu_scope();
            let exists = self.shown_space_exists(&menu.shown)
                || (self.terminal.core_mode && self.named_close_unavailable(&menu.shown).is_none());
            if !host_menus::rename_scope_valid(&menu.shown, &current, exists) {
                return Err(crate::Error::NativeMenu("menu target changed"));
            }
            crate::qa_ax::count("space_menu_close");
            let name = match &menu.row {
                PressedRow::Space { name, .. } => name.clone(),
                _ => String::new(),
            };
            return self.begin_space_close(&menu.shown, &name, menu.at);
        }
        self.run_menu_item(item, &menu.shown, window, cx)
    }

    /// The open long-press menu, drawn over everything at the press.
    pub(crate) fn render_long_press_menu(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.shell.sidebar.long_press.clone()?;
        let target = match &menu.row {
            PressedRow::Host(host) => host.clone(),
            PressedRow::Space { name, .. } => name.clone(),
            PressedRow::Forward { host, remote } => {
                return self.render_forward_menu(host, *remote, menu.at, cx);
            }
        };
        let mut list = div()
            .id("sidebar-long-press")
            .w(px(MENU_WIDTH))
            .py_1()
            .rounded(radius::of(radius::EDIT_BAR))
            .bg(rgb(color::RAISED))
            .text_color(rgb(color::TEXT))
            .occlude()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.shell.sidebar.long_press = None;
                cx.notify();
            }));
        for entry in &menu.entries {
            let item = entry.item;
            list = list.child(
                div()
                    .id(gpui::ElementId::Name(
                        format!("sidebar-long-press-{}", item.name()).into(),
                    ))
                    .debug_selector(move || format!("sidebar-long-press-{}", item.name()))
                    .menu_hover(entry.enabled)
                    .min_h(px(ITEM_HEIGHT))
                    .px(px(metric::INSET))
                    .flex()
                    .flex_col()
                    .justify_center()
                    .text_color(rgb(if entry.enabled { color::TEXT } else { 0x6b7080 }))
                    .child(host_menus::long_press_label(item, &target))
                    .children(match item {
                        MenuItemId::Space(SpaceMenuItem::Rename) => crate::qa_ax::mark(
                            crate::qa_ax::ids::SIDEBAR_SPACE_RENAME,
                            "Rename space",
                        ),
                        MenuItemId::Space(SpaceMenuItem::Close) => crate::qa_ax::mark(
                            crate::qa_ax::ids::SIDEBAR_SPACE_CLOSE,
                            "Close space",
                        ),
                        _ => None,
                    })
                    .children(entry.reason.map(|why| {
                        div()
                            .text_points(text::SECONDARY)
                            .text_color(rgb(0x9ca3af))
                            .child(why)
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Err(e) = this.pick_long_press(item, window, cx) {
                            this.terminal.live.status = e.to_string();
                        }
                        cx.notify();
                    }))
                    .when(
                        item == MenuItemId::Host(host_menus::HostMenuItem::ForwardPort),
                        |row| {
                            row.relative().children(crate::qa_ax::mark(
                                crate::qa_ax::ids::HOST_MENU_FORWARD,
                                host_menus::HostMenuItem::ForwardPort.label(),
                            ))
                        },
                    ),
            );
        }
        if let PressedRow::Host(host) = &menu.row {
            list = list
                .children(self.host_menu_moves(host, cx))
                .children(self.host_menu_forwards(host, cx));
        }
        list = list.children(self.space_terminals_item(&menu, cx));
        Some(
            deferred(beside(self.shell.sidebar.pressed, menu.at).child(list))
                .with_priority(1)
                .into_any_element(),
        )
    }
}

// SidebarSpec.dc.html:42, agent actions popover; a forward row's menu too.
pub(super) const AGENT_MENU_WIDTH: f32 = 224.;

pub(super) fn long_press_layer(row: PressedRow, cx: &mut Context<Smoke>) -> impl IntoElement {
    row_press_layer(cx, move |app, at| app.sidebar_long_press(row.clone(), at))
}

impl Smoke {
    /// A secondary click (the pointer's second button, or a Control-click)
    /// on a space row opens the row's long-press menu at the pointer (#231).
    /// GPUI gets UIKit's secondary button as `MouseButton::Right`
    /// (herdr-uikit `window/convert.rs` `mouse_button`); herdr-uikit has no
    /// native context menu for GPUI elements, so this is the same GPUI menu.
    pub(super) fn secondary_row_press(&mut self, row: PressedRow, at: Point<Pixels>) {
        crate::qa_ax::count("row_menu_secondary");
        self.sidebar_long_press(row, at);
    }
}

/// An AGENTS row's long press opens its menu (Herdr 1 and Herdr 2 rows,
/// SH1-347), through the same opener as a secondary click.
pub(super) fn agent_press_layer(menu: AgentMenu, cx: &mut Context<Smoke>) -> impl IntoElement {
    row_press_layer(cx, move |app, at| app.open_agent_menu(menu.clone(), at))
}

/// Where a Control-click was pressed: iPadOS treats it as a secondary click,
/// so it opens the menu of what it is on.
pub(crate) fn control_click(event: &gpui::ClickEvent) -> Option<Point<Pixels>> {
    let gpui::ClickEvent::Mouse(click) = event else {
        return None;
    };
    crate::edit_menu_gestures::secondary_press(click.down.button, &click.down.modifiers)
        .then_some(click.down.position)
}

/// The row under the last press.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Pressed {
    row: Bounds<Pixels>,
    /// The top of the software keyboard, while it is up. GPUI places a menu
    /// in the whole window, the part under the keyboard too.
    keyboard: Option<Pixels>,
}

impl Pressed {
    /// Whether a menu has more room over `above` than from `below` down to
    /// the keyboard.
    fn goes_up(self, above: Pixels, below: Pixels) -> bool {
        self.keyboard.is_some_and(|top| top - below < above)
    }
}

impl Smoke {
    pub(crate) fn note_pressed(&mut self, row: Bounds<Pixels>, window: &Window) {
        let covered = self.platform_insets(window).ime.bottom;
        let keyboard = (covered > px(0.)).then(|| window.viewport_size().height - covered);
        self.shell.sidebar.pressed = Some(Pressed { row, keyboard });
    }
}

/// A menu opened at `at`: below the pressed row, or above it where there is
/// no room, so that the row it is about stays in view.
pub(crate) fn beside(pressed: Option<Pressed>, at: Point<Pixels>) -> Anchored {
    let menu = anchored().snap_to_window();
    let up = |above, below| pressed.is_some_and(|pressed| pressed.goes_up(above, below));
    let row = pressed.map(|pressed| pressed.row);
    match row.filter(|row| row.contains(&at)) {
        Some(row) => {
            let line = Bounds::new(point(at.x, row.top()), size(px(0.), row.size.height));
            if up(row.top(), row.bottom()) {
                menu.attach(line, Anchor::TopLeft)
                    .anchor(Anchor::BottomLeft)
            } else {
                menu.attach(line, Anchor::BottomLeft)
            }
        }
        None if up(at.y, at.y) => menu.position(at).anchor(Anchor::BottomLeft),
        None => menu.position(at),
    }
}

/// Handles a native long press without forwarding it to the terminal, and
/// notes the row that any press lands on (`beside`).
pub(crate) fn row_press_layer(
    cx: &mut Context<Smoke>,
    open: impl Fn(&mut Smoke, Point<Pixels>) + Clone + 'static,
) -> impl IntoElement {
    let entity = cx.entity().downgrade();
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, _| {
            let open = open.clone();
            let entity = entity.clone();
            let (row, pressed) = (hitbox.clone(), entity.clone());
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture && row.is_hovered_at(event.position, window) {
                    let _ = pressed.update(cx, |this, _| this.note_pressed(row.bounds, window));
                }
            });
            window.on_mouse_event(move |event: &LongPressEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble
                    || event.phase != TouchPhase::Started
                    || window.default_prevented()
                    || !hitbox.is_hovered_at(event.start_position, window)
                {
                    return;
                }
                let _ = entity.update(cx, |this, cx| {
                    this.note_pressed(hitbox.bounds, window);
                    open(this, event.start_position);
                    cx.notify();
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
