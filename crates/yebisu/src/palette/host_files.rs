//! The palette's row for the connected host's files (docs/host-files.md).
//! Like `telnet`, it is no command of the catalog: it appears only for typed
//! text that finds its words.
use super::model::{Selection, matches_words};
use crate::{
    app::Smoke,
    host_files::{reader::Ask, text},
    shell::style::{color, metric, tint},
};
use gpui::{prelude::*, *};

const LABEL: &str = "Browse files";

/// Whether `query` finds the row.
pub(super) fn found(query: &str) -> bool {
    let query = query.trim().to_lowercase();
    !query.is_empty() && matches_words(LABEL, &query)
}

impl Smoke {
    /// Opens the sheet for the focused terminal's folder.
    pub(super) fn run_palette_files(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let folder = self.focused_folder()?;
        if self.open_files_sheet(Ask::Folder(folder), window, cx) {
            Ok(())
        } else {
            Err("Files are not available now".into())
        }
    }

    pub(super) fn palette_files_row(&self, selected: bool, cx: &mut Context<Self>) -> AnyElement {
        let host = self.setup.host_name(&self.terminal.reconnect.target);
        let folder = self.focused_folder();
        let detail = match &folder {
            Ok(folder) => format!("{} on {host}", text::name(folder.as_str())),
            Err(reason) => reason.clone(),
        };
        div()
            .id("palette-files")
            .debug_selector(|| "palette-files".into())
            .role(Role::Button)
            .aria_label(format!("{LABEL}, {detail}"))
            .min_h(px(metric::TOUCH))
            .px_4()
            .py_2()
            .when(selected, |row| row.bg(Rgba::from(tint::SELECTED)))
            .when(folder.is_err(), |row| row.text_color(rgb(color::MUTED)))
            .child(LABEL)
            .child(div().truncate().text_color(rgb(color::MUTED)).child(detail))
            .on_click(cx.listener(move |this, _, window, cx| {
                if let Some(session) = this.actions.palette.session.as_mut() {
                    session.selected = Some(Selection::Files);
                }
                this.activate_palette(window, cx);
                cx.notify();
            }))
            .into_any_element()
    }
}
