//! The button over a tab that keeps the size it has on the computer: it says
//! that size and gives the tab this iPad's.
use crate::{
    app::Smoke,
    core::Command,
    shell::{
        style::{color, metric, radius, shadow, text, weight},
        text_size::TextPoints as _,
    },
};
use gpui::{AnyElement, Context, Role, div, prelude::*, px, rgb};

const FIT: &str = "Fit to iPad";

impl Smoke {
    /// Shown while the tab has another size than this iPad would give it.
    pub(in crate::shell) fn render_size_chip(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let live = &self.terminal.live;
        if !self.terminal.core_mode || !live.watching || self.input_modal() {
            return None;
        }
        let frame = &live.surface.as_ref()?.frame;
        let own = self.terminal.size?.surface_size;
        if (frame.width, frame.height) == (own.cols, own.rows) {
            return None;
        }
        let size = format!("Computer's size, {} × {}", frame.width, frame.height);
        Some(
            div()
                .id("shell-fit-tab")
                .debug_selector(|| "shell-fit-tab".into())
                .absolute()
                .right(px(metric::INSET))
                .bottom(px(metric::INSET))
                .h(px(metric::TOUCH))
                .px(px(metric::INSET))
                .flex()
                .items_center()
                .gap(px(metric::INLINE_GAP))
                .rounded(radius::of(radius::EDIT_BAR))
                .bg(rgb(color::RAISED))
                .shadow(vec![shadow::EDIT_BAR.box_shadow()])
                .role(Role::Button)
                .aria_label(format!("{FIT}. {size}"))
                .occlude()
                .text_points(text::SECONDARY)
                .child(div().text_color(rgb(color::MUTED)).child(size))
                .child(
                    div()
                        .text_color(rgb(color::ACCENT))
                        .font_weight(weight::SEMIBOLD)
                        .child(FIT),
                )
                .children(crate::qa_ax::mark(crate::qa_ax::ids::FIT_TAB, FIT))
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Err(error) = this.try_core_command(Command::TakeSize) {
                        this.terminal.live.status = error.to_string();
                    }
                    cx.stop_propagation();
                    cx.notify();
                }))
                .into_any_element(),
        )
    }
}
