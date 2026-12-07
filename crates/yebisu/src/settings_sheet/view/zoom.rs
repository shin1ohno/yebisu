//! The Display page's app zoom: it undoes a size without a keyboard.
use super::{button, choice_row};
use crate::{
    app::Smoke,
    qa_ax::{self, ids},
    shell::style::metric,
    text_scale::Step,
};
use gpui::{Context, Div, Role, div, prelude::*, px};

const TITLE: &str = "Zoom";

impl Smoke {
    pub(super) fn settings_zoom(&self, cx: &mut Context<Self>) -> Div {
        let options = div()
            .id("settings-zoom")
            .role(Role::Group)
            .aria_label(TITLE)
            .flex()
            .flex_shrink_0()
            .gap(px(metric::INLINE_GAP))
            .child(self.zoom_button(Step::Smaller, "Smaller", cx))
            .child(self.zoom_button(Step::Reset, "100%", cx))
            .child(self.zoom_button(Step::Larger, "Larger", cx));
        let shown = self.text_scale.shown().percent();
        choice_row(format!("{TITLE}: {shown}%"), None, options)
    }

    fn zoom_button(
        &self,
        step: Step,
        label: &'static str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        // The page has another Smaller and Larger, for the terminal's font.
        let (id, spoken, mark) = match step {
            Step::Smaller => (
                "settings-zoom-smaller",
                "Zoom out",
                qa_ax::mark(ids::SETTINGS_ZOOM_SMALLER, label),
            ),
            Step::Reset => (
                "settings-zoom-reset",
                "Zoom to 100%",
                qa_ax::mark(ids::SETTINGS_ZOOM_RESET, label),
            ),
            Step::Larger => (
                "settings-zoom-larger",
                "Zoom in",
                qa_ax::mark(ids::SETTINGS_ZOOM_LARGER, label),
            ),
        };
        button(id, label, self.text_scale.can(step))
            .aria_label(spoken)
            .relative()
            .flex()
            .items_center()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.step_text_scale(step, cx);
            }))
            .children(mark)
    }
}
