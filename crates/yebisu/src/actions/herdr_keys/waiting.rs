//! Where a key goes under Herdr's bindings, for every way a key arrives, and
//! the chip that says the next one is the app's.
use super::Route;
use crate::{
    app::Smoke,
    shell::style::{color, metric, radius},
};
use gpui::{AnyElement, Context, KeyDownEvent, Window, div, prelude::*, px, rgb};

impl Smoke {
    pub(crate) fn route_host_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> Route {
        let context = self.herdr_prefix_context();
        if context {
            self.poll_host_keys(cx);
        }
        let before = self.actions.host_keys.waiting_label(&self.terminal);
        let route = self.actions.host_keys.route(
            &self.terminal,
            self.board.selection,
            context,
            self.actions.use_server_keybindings,
            self.actions.key_style,
            event,
        );
        if self.actions.host_keys.waiting_label(&self.terminal) != before {
            cx.notify();
        }
        if let Some(until) = self.actions.host_keys.repeating() {
            let left = until.saturating_duration_since(std::time::Instant::now());
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(left).await;
                // The view may be gone with its window.
                let _ = this.update(cx, |_, cx| cx.notify());
            })
            .detach();
        }
        route
    }

    /// Before each draw: what waits for a key ends when the terminal has
    /// none to give (`HostKeys::settle`).
    pub(crate) fn settle_host_keys(&mut self, window: &Window) {
        // Find, the palette and every field of a sheet take the focus.
        let row = self.actions.host_keys.is_unfocused() && self.compact_row_alone(window);
        let here = (row || self.terminal_focus.is_focused(window)) && !self.input_modal();
        self.actions
            .host_keys
            .settle(&self.terminal, self.board.selection, here);
    }

    /// `ctrl+b …` in the status bar while a prefix waits for its key (#1488).
    pub(crate) fn render_prefix_chip(&self) -> Option<AnyElement> {
        let label = self
            .actions
            .herdr_prefix
            .then(|| self.actions.host_keys.waiting_label(&self.terminal))??;
        Some(
            div()
                .id("prefix-pending")
                .debug_selector(|| "prefix-pending".into())
                .role(gpui::Role::Status)
                .aria_label(label.clone())
                // It comes for a moment: the keys beside it stay where they are.
                .min_w_0()
                .truncate()
                .px(px(metric::SMALL_INSET))
                .rounded(radius::of(radius::CONTROL))
                .bg(rgb(color::RAISED))
                .text_color(rgb(color::TEXT))
                .child(label)
                .into_any_element(),
        )
    }
}
