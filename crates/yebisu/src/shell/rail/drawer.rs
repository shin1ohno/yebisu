//! The sidebar as a drawer over the terminals (issue 875), with Settings ›
//! Sidebar › Open sidebar: Over terminals. The rail is then the sidebar's
//! only place in the layout, so opening and closing it changes no terminal's
//! size, and a window too narrow for both has room for it too. Command-B and
//! the same buttons open and close it; so do a tap beside it and a tap on a
//! row that goes somewhere, as in a compact window (`compact/panels.rs`).
use crate::{
    app::Smoke,
    layout::{Layout, SIDEBAR_WIDTH, SidebarSide},
    shell::style::{color, shadow, tint},
};
use gpui::{AnyElement, Context, MouseButton, Role, Window, div, prelude::*, px, rgb};

impl Smoke {
    /// The drawer is open, over the rail and the terminals.
    pub(crate) fn sidebar_drawer_open(&self) -> bool {
        self.sidebar_look.opens_over && self.shell.rail.drawer
    }

    pub(crate) fn close_sidebar_drawer(&mut self) {
        self.shell.rail.drawer = false;
    }

    /// The drawer over a frame laid out as `layout`, whose rail stays.
    pub(in crate::shell) fn render_sidebar_drawer(
        &mut self,
        layout: &Layout,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        // A sheet took over, or the rail gave way to the compact window.
        if self.input_modal() || !layout.sidebar_collapsed {
            self.shell.rail.drawer = false;
        }
        if !self.sidebar_drawer_open() {
            return None;
        }
        // It covers the rail, on whichever side that is.
        let side = self.look.sidebar_side;
        let room = match side {
            SidebarSide::Left => f32::from(window.viewport_size().width) - layout.sidebar.x,
            SidebarSide::Right => layout.sidebar.right(),
        };
        let mut over = layout.clone();
        over.sidebar_collapsed = false;
        over.sidebar.width = SIDEBAR_WIDTH.min(room);
        if side == SidebarSide::Right {
            over.sidebar.x = layout.sidebar.right() - over.sidebar.width;
        }
        let place = over.sidebar;
        let sidebar = self.render_sidebar_column(&over, cx)?;
        let selection = self.board.selection;
        let going = |this: &Self| {
            let navigating = this.terminal.navigating.as_ref();
            navigating.map(|navigation| navigation.request.clone())
        };
        let before = going(self);
        let backdrop = div()
            .id("shell-sidebar-backdrop")
            .debug_selector(|| "shell-sidebar-backdrop".into())
            .absolute()
            .inset_0()
            .role(Role::Button)
            .aria_label("Close sidebar")
            .occlude()
            .bg(gpui::Rgba::from(tint::SHEET_SCRIM))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window: &mut Window, cx| {
                    this.shell.rail.drawer = false;
                    window.prevent_default();
                    cx.stop_propagation();
                    cx.notify();
                }),
            );
        let panel = div()
            .id("shell-sidebar-drawer")
            .debug_selector(|| "shell-sidebar-drawer".into())
            .absolute()
            .left(px(place.x))
            .top(px(place.y))
            .w(px(place.width))
            .h(px(place.height))
            .occlude()
            .map(|panel| match side {
                SidebarSide::Left => panel.border_r_1(),
                SidebarSide::Right => panel.border_l_1(),
            })
            .border_color(rgb(color::RAISED))
            .shadow(vec![shadow::POPOVER.box_shadow()])
            .child(sidebar)
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.board.selection != selection || going(this) != before {
                    this.shell.rail.drawer = false;
                    cx.notify();
                }
            }));
        Some(
            div()
                .absolute()
                .inset_0()
                .child(backdrop)
                .child(panel)
                .into_any_element(),
        )
    }
}
