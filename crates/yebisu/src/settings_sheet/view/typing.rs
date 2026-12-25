//! Settings > About: what predicted echo did since the app started or the
//! last Reset. Counts and times only, built each time the page is drawn and
//! never logged (`predict/report.rs`).
use super::button;
use crate::{app::Smoke, i18n::typing::text, shell::style::metric};
use gpui::{ClipboardItem, Context, Div, div, prelude::*, px};

impl Smoke {
    pub(super) fn settings_typing_report(&self, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(px(metric::INLINE_GAP))
            .child(
                div()
                    .id("settings-typing-report")
                    .debug_selector(|| "settings-typing-report".into())
                    .child(self.typing.report()),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(metric::INLINE_GAP))
                    .child(
                        button("settings-typing-copy", text("typing-report-copy"), true).on_click(
                            cx.listener(|this, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    this.typing.report(),
                                ));
                            }),
                        ),
                    )
                    .child(
                        button("settings-typing-reset", text("typing-report-reset"), true)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.typing.reset_report();
                                cx.notify();
                            })),
                    ),
            )
    }
}
