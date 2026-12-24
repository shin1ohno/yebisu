//! The Inbox from the rail. Its button expands the sidebar to the Inbox;
//! where the window is too narrow for the sidebar, the list opens over the
//! terminal instead, beside the rail.
use crate::{
    app::Smoke,
    layout::{Layout, RULE, SIDEBAR_WIDTH},
    settings::sidebar_view::SidebarView,
    shell::style::{color, shadow, tint},
};
use gpui::{AnyElement, Context, MouseButton, Role, div, prelude::*, px, rgb};

impl Smoke {
    /// The rail's Inbox button.
    pub(crate) fn open_inbox_from_rail(&mut self, cx: &mut Context<Self>) {
        self.show_sidebar_view(SidebarView::Inbox, cx);
        self.shell.inbox.drawer = !self.expand_sidebar() && !self.shell.inbox.drawer;
    }

    /// An agent or a space was opened from a list over the terminal: show it.
    pub(crate) fn close_list_over_terminal(&mut self) {
        self.shell.inbox.drawer = false;
        self.close_compact_panel();
    }

    pub(in crate::shell) fn render_inbox_drawer(
        &mut self,
        layout: &Layout,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        // The sidebar is back, or a sheet took the screen.
        self.shell.inbox.drawer &= self.sidebar_forced_rail() && !self.input_modal();
        if !self.shell.inbox.drawer {
            return None;
        }
        let list = self.render_sidebar_list(cx);
        let selection = self.board.selection;
        let request = |this: &Self| this.terminal.navigating.as_ref().map(|n| n.request.clone());
        let navigation = request(self);
        let left = layout.sidebar.x + layout.sidebar.width + RULE;
        Some(
            div()
                .absolute()
                .top(px(layout.tab_row.y))
                .bottom_0()
                .left(px(left))
                .right_0()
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
                        .border_r_1()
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
