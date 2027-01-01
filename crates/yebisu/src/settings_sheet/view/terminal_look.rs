//! The Display page's rows for how terminals look: the CJK face, the line
//! height, the cursor, and hiding the text from others.
use super::{button, choice_row, segment, segments};
use crate::{
    app::Smoke,
    settings::{Values, terminal_look::CursorStyle},
    settings_pages::{choices, fonts::cjk_families},
    shell::style::metric,
};
use gpui::{Context, Div, div, prelude::*, px};

impl Smoke {
    pub(super) fn settings_terminal_look(
        &self,
        values: &Values,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(px(metric::INLINE_GAP))
            .children(self.cjk_row(values, enabled, cx))
            .child(line_height_row(values, enabled, cx))
            .child(cursor_row(values, enabled, cx))
            .child(self.settings_choices(&[(None, &choices::DISPLAY)], values, enabled, cx))
    }

    /// Nothing until an installed family with CJK text is known.
    fn cjk_row(&self, values: &Values, enabled: bool, cx: &mut Context<Self>) -> Option<Div> {
        const TITLE: &str = "Chinese, Japanese and Korean font";
        let families = cjk_families(&self.settings_fonts, values.font.cjk.as_deref());
        if families.is_empty() {
            return None;
        }
        let mut options = segments(TITLE).flex_wrap().flex_shrink(1.);
        let choices = std::iter::once(None).chain(families.into_iter().map(Some));
        for (index, family) in choices.enumerate() {
            let label = family.clone().unwrap_or_else(|| "Automatic".into());
            let id = format!("settings-cjk-font-{index}");
            options = options.child(
                segment(id, label, values.font.cjk == family, enabled).on_click(cx.listener(
                    move |this, _, _, cx| {
                        let mut values = this.settings_values();
                        values.font.cjk = family.clone();
                        this.apply_settings(values, cx);
                    },
                )),
            );
        }
        let detail = "For text the terminal font does not have.";
        Some(choice_row(TITLE, Some(detail), options))
    }
}

fn line_height_row(values: &Values, enabled: bool, cx: &mut Context<Smoke>) -> Div {
    let steps = [
        ("settings-line-height-tighter", "Tighter", -1.),
        ("settings-line-height-looser", "Looser", 1.),
    ];
    let mut options = div()
        .id("settings-line-height")
        .flex()
        .flex_shrink_0()
        .gap(px(metric::INLINE_GAP));
    for (id, label, step) in steps {
        let can = values.font.stepped_line_height(step) != values.font.line_height;
        options = options.child(button(id, label, enabled && can).on_click(cx.listener(
            move |this, _, _, cx| {
                let mut values = this.settings_values();
                values.font.line_height = values.font.stepped_line_height(step);
                this.apply_settings(values, cx);
            },
        )));
    }
    let percent = (values.font.line_height * 100.).round();
    choice_row(format!("Line height: {percent}%"), None, options)
}

fn cursor_row(values: &Values, enabled: bool, cx: &mut Context<Smoke>) -> Div {
    let mut options = segments("Cursor");
    for style in CursorStyle::ALL {
        let id = format!("settings-cursor-{}", style.label());
        options = options.child(
            segment(
                id,
                style.label(),
                values.terminal_look.cursor == style,
                enabled,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                let mut values = this.settings_values();
                values.terminal_look.cursor = style;
                this.apply_settings(values, cx);
            })),
        );
    }
    let detail = "For programs that do not choose one themselves.";
    choice_row("Cursor", Some(detail), options)
}

#[cfg(test)]
#[path = "../tests/terminal_look.rs"]
mod tests;
