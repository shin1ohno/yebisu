//! Settings > About: what did not arrive, and the typing record to copy.
use super::{button, group_heading};
use crate::{
    app::Smoke,
    shell::style::{color, metric},
};
use gpui::{ClipboardItem, Context, Div, div, prelude::*, px, rgb};

/// What a person who sends the record gives away.
const PRIVACY: &str = "The typing record shows how many characters were typed, roughly how fast, and which of them were capitals, digits, signs or spaces. It also shows how long a text was that a field opened with or that was pasted into one. Apart from the space it never shows which letter, digit or sign it was.";
const COPY: &str = "Copy typing record";

impl Smoke {
    pub(super) fn settings_typing_report(&self, cx: &mut Context<Self>) -> Div {
        let copy =
            button("settings-typing-copy", COPY, true).on_click(cx.listener(|this, _, _, cx| {
                let record = this.typing_report().record;
                cx.write_to_clipboard(ClipboardItem::new_string(record));
            }));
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
                    .child(self.typing_report().refused),
            )
            .child(div().text_color(rgb(color::MUTED)).child(PRIVACY))
            .child(copy)
    }
}
