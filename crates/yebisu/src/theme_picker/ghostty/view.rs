//! The Ghostty rows of Settings › Theme, below the built-in choices.
use super::read::Offer;
use crate::{
    app::Smoke,
    p15_settings_view::theme_row::theme_row,
    qa_ax::{self, ids},
    settings_sheet::button,
    shell::style::color,
};
use gpui::{AnyElement, Context, div, prelude::*, rgb};

impl Smoke {
    pub(crate) fn render_ghostty_theme(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut rows = div().flex().flex_col().gap_2();
        if let Some(imported) = &self.host_theme.palette {
            let label = imported.label();
            let mark = qa_ax::mark(ids::SETTINGS_THEME_GHOSTTY, label.clone());
            rows = rows.child(
                theme_row("ghostty", label, self.host_theme.selected)
                    .on_click(cx.listener(|this, _, _, cx| this.choose_ghostty_theme(cx)))
                    .children(mark),
            );
        }
        let target = &self.terminal.reconnect.target;
        let host = self.setup.host_name(target);
        let offer = self.ghostty_import.offer(&self.terminal);
        let label = match offer {
            Offer::Disconnected => "Use Ghostty colours".to_owned(),
            Offer::Reading => format!("Reading Ghostty colours from {}…", host.display()),
            Offer::Ending | Offer::Ready => {
                format!("Use Ghostty colours from {}", host.display())
            }
        };
        let ready = offer == Offer::Ready;
        let note = match offer {
            Offer::Disconnected => Some("Connect to a host to read its Ghostty colours."),
            Offer::Ending => Some("An earlier read is ending."),
            Offer::Reading => None,
            Offer::Ready => self.ghostty_import.failure(target),
        };
        rows.child(
            button("ghostty-read", label.clone(), ready)
                .when(ready, |row| {
                    row.on_click(cx.listener(|this, _, _, cx| this.import_ghostty_theme(cx)))
                })
                .children(qa_ax::mark(ids::SETTINGS_THEME_GHOSTTY_READ, label)),
        )
        .children(note.map(|note| {
            div()
                .debug_selector(|| "ghostty-note".into())
                .text_color(rgb(color::MUTED))
                .child(note.to_owned())
        }))
        .into_any_element()
    }
}
