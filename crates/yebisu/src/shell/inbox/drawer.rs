//! The Inbox from the rail. Its button expands the sidebar to the Inbox;
//! where the window is too narrow for the sidebar, the list opens over the
//! terminal instead, beside the rail.
use crate::{
    app::Smoke,
    layout::{Layout, RULE, SIDEBAR_WIDTH, SidebarSide},
    settings::sidebar_view::SidebarView,
    shell::{
        list_window::ListView,
        style::{color, shadow, tint},
    },
};
use gpui::{AnyElement, Context, MouseButton, Role, Window, div, prelude::*, px, rgb};

impl Smoke {
    /// The rail's Inbox button.
    pub(crate) fn open_inbox_from_rail(&mut self, cx: &mut Context<Self>) {
        self.show_sidebar_view(SidebarView::Inbox, cx);
        self.shell.inbox.drawer = !self.expand_sidebar() && !self.shell.inbox.drawer;
    }

    /// An agent or a space was opened from a list over the terminal: show it.
    pub(crate) fn close_list_over_terminal(&mut self) {
        self.shell.inbox.drawer = false;
        self.close_sidebar_drawer();
        self.close_compact_panel();
    }

    pub(in crate::shell) fn render_inbox_drawer(
        &mut self,
        layout: &Layout,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        // The sidebar is back, or a sheet took the screen.
        self.shell.inbox.drawer &= self.sidebar_forced_rail() && !self.input_modal();
        if !self.shell.inbox.drawer {
            return None;
        }
        let height = f32::from(window.viewport_size().height);
        let list = ListView::new(self.shell.indicators.inbox_drawer.handle(), height);
        let list = self.render_sidebar_list(list, cx);
        let selection = self.board.selection;
        let request = |this: &Self| this.terminal.navigating.as_ref().map(|n| n.request.clone());
        let navigation = request(self);
        // The list opens beside the rail, on whichever side that is.
        let side = self.look.sidebar_side;
        let (left, right) = match side {
            SidebarSide::Left => (px(layout.sidebar.right() + RULE), px(0.)),
            SidebarSide::Right => (
                px(0.),
                window.viewport_size().width - px(layout.sidebar.x - RULE),
            ),
        };
        Some(
            div()
                .absolute()
                .top(px(layout.tab_row.y))
                .bottom_0()
                .left(left)
                .right(right)
                .child(
                    div()
                        .id("inbox-drawer-backdrop")
                        .debug_selector(|| "inbox-drawer-backdrop".into())
                        .absolute()
                        .inset_0()
                        .role(Role::Button)
                        .aria_label("Close list")
                        .occlude()
                        .bg(gpui::Rgba::from(tint::SHEET_SCRIM))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                this.shell.inbox.drawer = false;
                                window.prevent_default();
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        ),
                )
                .child(
                    div()
                        .id("inbox-drawer")
                        .debug_selector(|| "inbox-drawer".into())
                        .occlude()
                        .relative()
                        .flex()
                        .flex_col()
                        .h_full()
                        .w(px(SIDEBAR_WIDTH))
                        .max_w_full()
                        .map(|panel| match side {
                            SidebarSide::Left => panel.border_r_1(),
                            SidebarSide::Right => panel.ml_auto().border_l_1(),
                        })
                        .border_color(rgb(color::RAISED))
                        .bg(rgb(color::SURFACE))
                        .shadow(vec![shadow::POPOVER.box_shadow()])
                        .child(self.render_sidebar_switch(cx))
                        .child(
                            div()
                                .id("inbox-drawer-list")
                                .flex_1()
                                .min_h_0()
                                .restrict_scroll_to_axis()
                                .overflow_y_scroll()
                                .track_scroll(self.shell.indicators.inbox_drawer.handle())
                                .child(list)
                                .child(self.shell.indicators.inbox_drawer.thumb())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if this.board.selection != selection
                                        || request(this) != navigation
                                    {
                                        this.shell.inbox.drawer = false;
                                        cx.notify();
                                    }
                                })),
                        ),
                )
                .into_any_element(),
        )
    }
}
