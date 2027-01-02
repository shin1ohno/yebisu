//! Settings › Sidebar › Measure, beside the choice of the screen: a round of
//! a comparison begins with both, so nobody has to go to two places. It says
//! what is written, where the files are, and deletes them.
use super::{button, choice_row, segment, segments};
use crate::{
    app::Smoke,
    settings::Values,
    shell::{
        style::{color, metric, text},
        text_size::TextPoints as _,
    },
};
use gpui::{Context, Div, div, prelude::*, px, rgb};

/// What it does and what it never does, in the words of its owner.
const WRITES: &str = "Writes down when and where you touch the app, and when agents wait. Never a \
                      name, a key or any other text. A red mark at the upper edge shows while it \
                      is on. Tap On again for the next round.";
/// The Files app shows it because Info.plist shares the app's documents.
const PLACE: &str = "The files are in the Files app, On My iPad, yebisu, measure, for 30 days.";
const ENDED: &str = "The last file could not be written to its end.";

impl Smoke {
    pub(super) fn settings_measure(
        &self,
        values: &Values,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let recorder = crate::measure::here();
        let mut options = segments("Measure");
        for (on, id, label) in [
            (false, "settings-measure-off", "Off"),
            (true, "settings-measure-on", "On"),
        ] {
            let selected = values.measure == on;
            options = options.child(
                segment(id.into(), label, selected, enabled)
                    .on_click(cx.listener(move |this, _, _, cx| this.choose_measure(on, cx))),
            );
        }
        let files = recorder.counted().unwrap_or_default();
        let several = if files == 1 { "file" } else { "files" };
        let words = match files {
            0 => "Delete files".into(),
            _ if self.sure_to_delete() => format!("Tap again to delete {files} {several}"),
            _ => format!("Delete {files} {several}"),
        };
        let delete = button("settings-measure-delete", words, files > 0).on_click(cx.listener(
            move |this, _, _, cx| {
                if files > 0 {
                    this.delete_measured(cx);
                }
            },
        ));
        let notes = [WRITES, if recorder.has_failed() { ENDED } else { PLACE }];
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(choice_row("Measure", None, options))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(px(metric::INLINE_GAP))
                    .pt(px(metric::INLINE_GAP))
                    .text_points(text::SECONDARY)
                    .text_color(rgb(color::MUTED))
                    .children(notes)
                    .child(delete),
            )
    }
}
