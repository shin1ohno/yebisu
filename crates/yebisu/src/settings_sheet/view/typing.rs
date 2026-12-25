//! Settings > About: what did not arrive, and the typing record to copy.
use super::{button, group_heading};
use crate::{
    app::Smoke,
    shell::style::{color, metric},
};
use gpui::{ClipboardItem, Context, Div, div, prelude::*, px, rgb};

/// What a person who sends the record gives away.
const PRIVACY: &str = "The typing record shows how many characters were typed and which of them were digits, never which characters.";
const COPY: &str = "Copy typing record";

impl Smoke {
    pub(super) fn settings_typing_report(&self, cx: &mut Context<Self>) -> Div {
        let report = self.typing_report();
        let copy = report.record.map(|record| {
            button("settings-typing-copy", COPY, true).on_click(cx.listener(move |_, _, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(record.clone()));
            }))
        });
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(metric::INLINE_GAP))
            .child(group_heading("TYPING"))
            .child(
                div()
                    .id("settings-typing-refused")
                    .debug_selector(|| "settings-typing-refused".into())
                    .child(report.refused),
            )
            .children(copy.map(|copy| {
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(px(metric::INLINE_GAP))
                    .child(div().text_color(rgb(color::MUTED)).child(PRIVACY))
                    .child(copy)
            }))
    }
}
