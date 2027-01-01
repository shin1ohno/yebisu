//! The Input page's rows for a finger, a trackpad and a wheel.
use super::{Choice, choice_row, choices, group_heading, segment, segments};
use crate::{
    app::Smoke,
    settings::{Values, feel::ScrollSpeed},
};
use gpui::{Context, Div, div, prelude::*};

const TITLE: &str = "Scroll speed";
const DETAIL: &str = "How far a pan, a trackpad or a mouse wheel moves a terminal.";

impl Smoke {
    pub(super) fn settings_touch(
        &self,
        values: &Values,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut options = segments(TITLE);
        for (speed, label) in ScrollSpeed::OFFERED {
            let id = format!("settings-scroll-speed-{}", speed.percent());
            let selected = values.feel.scroll_speed == speed;
            options = options.child(segment(id, label, selected, enabled).on_click(cx.listener(
                move |this, _, _, cx| {
                    let mut values = this.settings_values();
                    values.feel.scroll_speed = speed;
                    this.apply_settings(values, cx);
                },
            )));
        }
        let groups: [(Option<&'static str>, &[Choice]); 1] = [(None, &choices::TOUCH)];
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(group_heading("SCROLLING AND TOUCH").pb_1())
            .child(choice_row(TITLE, Some(DETAIL), options))
            .child(self.settings_choices(&groups, values, enabled, cx))
    }
}
