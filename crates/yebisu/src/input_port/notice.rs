//! What was typed and did not arrive, or why a shortcut did nothing: one line
//! over everything that is open, until the next key or a tap on it. The
//! status line has it as well, but a small window, the first run and a sheet
//! show none.
use crate::{
    app::Smoke,
    front_layer::front_layer,
    layout::TAB_ROW_HEIGHT,
    shell::style::{color, metric, radius},
};
use gpui::{AnyElement, Context, Window, div, prelude::*, px, rgb};

/// Below the tabs, which stay free to tap.
const TOP: f32 = TAB_ROW_HEIGHT + metric::INLINE_GAP;

impl Smoke {
    pub(crate) fn render_input_notice(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let status = self.actions.key_status.as_ref()?;
        if !status.input || !status.current(&self.terminal, self.board.selection) {
            return None;
        }
        let text = div()
            .id("input-notice")
            .debug_selector(|| "input-notice".into())
            .occlude()
            .p_2()
            .rounded(px(radius::CONTROL))
            .border_1()
            .border_color(rgb(color::YELLOW))
            .bg(rgb(color::RAISED))
            .text_color(rgb(color::TEXT))
            .child(status.text.clone())
            .on_click(cx.listener(|this, _, _, cx| {
                this.actions.key_status = None;
                cx.notify();
            }));
        let layer = front_layer(text.into_any_element(), self.front_layers.clone());
        Some(
            div()
                .absolute()
                .top(self.platform_insets(window).safe_area.top + px(TOP))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .px_4()
                .child(layer)
                .into_any_element(),
        )
    }
}
