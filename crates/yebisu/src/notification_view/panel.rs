//! What the notification state draws over the terminal: the toast, a status
//! line for five seconds, and the Inbox's banners.
use super::{overlay_bottom, overlay_needed};
use crate::{
    app::Smoke,
    shell::{
        overlay::TOAST_MARGIN,
        style::{color, metric, radius},
    },
};
use gpui::{AnyElement, Context, Div, Window, div, prelude::*, px, rgb};

impl Smoke {
    pub(crate) fn render_notification(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        let status = self.notifications.visible_status();
        #[cfg(all(target_os = "ios", target_abi = "sim"))]
        let controls: Vec<AnyElement> = [self.p14_controls(cx), self.p14_paint(cx)]
            .into_iter()
            .flatten()
            .collect();
        #[cfg(not(all(target_os = "ios", target_abi = "sim")))]
        let controls: Vec<AnyElement> = Vec::new();
        // Nothing to show: draw nothing, so no filled box sits over the terminal.
        if !overlay_needed(
            self.notifications.toast.is_some() || self.has_banners(),
            status,
            !controls.is_empty(),
        ) {
            return div().absolute().size_0().into_any_element();
        }
        let plain =
            self.notifications.toast.is_some() || !status.is_empty() || !controls.is_empty();
        let mut panel = div()
            .debug_selector(|| "notification-panel".into())
            .absolute()
            .map(|panel| self.place_toast(panel, window))
            // L9: overlay O's toast width, 340 shrunk to the window width − 32.
            .max_w(self.toast_max_width(window))
            .p_2()
            .when(plain, |panel| {
                let style = self.toast_style(self.notifications.toast.as_ref().map(|t| t.kind));
                panel
                    .bg(rgb(style.fill))
                    .border_1()
                    .border_color(rgb(style.edge))
                    .rounded(radius::of(radius::POPOVER))
            })
            .text_color(rgb(color::TEXT))
            .when(self.has_banners(), |panel| {
                panel
                    .w(self.toast_max_width(window))
                    .children(self.render_banners(cx))
            });
        if let Some(toast) = &self.notifications.toast {
            let tag = toast.tag.clone();
            panel = panel.child(
                div()
                    .id("notification-toast")
                    .child(toast.title.clone())
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.open_notification(&tag, false, cx)),
                    )
                    .children(crate::qa_ax::mark(
                        crate::qa_ax::ids::NOTIFICATION_TOAST,
                        toast.title.clone(),
                    )),
            );
        }
        if !status.is_empty() {
            panel = panel.child(status.to_owned());
        }
        if !controls.is_empty() {
            // QA builds only: a fixed width keeps the P14 control from moving when the
            // status line appears or expires between recognizing it and tapping it.
            panel = panel.w(px(384.)).max_w(px(384.));
        }
        panel.children(controls).into_any_element()
    }

    /// Puts the panel in the chosen corner: under the tab row, or above the
    /// status bar and the software keyboard (herdr-app #419).
    fn place_toast(&self, panel: Div, window: &Window) -> Div {
        let corner = self.notifications.policy.corner;
        let panel = if corner.top() {
            let row = self.frame_layout(window).tab_row;
            panel.top(px(row.y + row.height + TOAST_MARGIN))
        } else {
            panel.bottom(overlay_bottom(&window.insets()) + self.toast_lift(window))
        };
        if corner.left() {
            panel.left(px(metric::INLINE_GAP))
        } else {
            panel.right(px(metric::INLINE_GAP))
        }
    }
}
