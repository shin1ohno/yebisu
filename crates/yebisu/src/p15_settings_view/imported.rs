//! The Theme page's imported theme: read from the clipboard, checked off the
//! UI thread, then kept beside the built-in themes. The choice between them is
//! this device's own and never drops the imported one.
use super::theme_row::theme_row;
use crate::{
    app::Smoke,
    handoff::Payload,
    settings_sheet::button,
    shell::style::{color, metric},
    theme::Theme,
    theme_picker::{
        Palette,
        custom::{CustomTheme, Error},
    },
};
use gpui::{Context, Div, Role, Task, div, prelude::*, px, rgb};
use std::sync::Arc;

const COPY_FIRST: &str = "Copy the text of a theme's JSON file first, then import it.";
const UNREADABLE: &str = "The imported theme could not be read. Import it again.";

/// One import at a time: a newer one replaces a check still running.
#[derive(Default)]
pub(crate) struct ThemeImport {
    check: Option<Task<()>>,
    /// Why the last import changed nothing.
    pub(crate) failure: Option<String>,
}

impl Smoke {
    /// The chosen theme's colours, for the terminal.
    pub(crate) fn terminal_theme(&self) -> Theme {
        Theme::chosen(self.local_theme, self.look.imported.as_deref())
    }

    pub(super) fn render_imported_theme(&self, cx: &mut Context<Self>) -> Div {
        let chosen = self.local_theme == Palette::Imported;
        let row = self.look.imported.as_ref().map(|theme| {
            let id = Palette::Imported.key();
            theme_row(id, theme.name.clone(), chosen).on_click(
                cx.listener(|this, _, _, cx| this.choose_local_theme(Palette::Imported, cx)),
            )
        });
        let failure = match &self.theme_import.failure {
            Some(failure) => Some(failure.clone()),
            None => (chosen && row.is_none()).then(|| UNREADABLE.to_owned()),
        };
        div()
            .flex()
            .flex_col()
            .gap(px(metric::INLINE_GAP))
            .children(row)
            .child(
                button("theme-import", "Import theme from clipboard", true)
                    .on_click(cx.listener(|this, _, _, cx| this.import_theme(cx))),
            )
            .children(failure.map(|failure| {
                div()
                    .id("theme-import-failure")
                    .debug_selector(|| "theme-import-failure".into())
                    .role(Role::Alert)
                    .text_color(rgb(color::YELLOW))
                    .child(failure)
            }))
    }

    pub(crate) fn import_theme(&mut self, cx: &mut Context<Self>) {
        self.theme_import = ThemeImport::default();
        cx.notify();
        let Ok(Payload::Text(text)) = crate::handoff_clipboard::read(false, cx) else {
            self.theme_import.failure = Some(COPY_FIRST.into());
            return;
        };
        let checked = cx.background_spawn(async move { CustomTheme::parse(text.as_bytes()) });
        self.theme_import.check = Some(cx.spawn(async move |weak, cx| {
            let result = checked.await;
            // The view may be gone; then nobody wants the theme.
            weak.update(cx, |this, cx| this.finish_theme_import(result, cx))
                .ok();
        }));
    }

    fn finish_theme_import(&mut self, result: Result<CustomTheme, Error>, cx: &mut Context<Self>) {
        match result {
            Ok(theme) => {
                self.look.imported = Some(Arc::new(theme));
                self.choose_local_theme(Palette::Imported, cx);
            }
            Err(error) => {
                self.theme_import.failure = Some(format!("Not imported: {error}."));
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
#[path = "imported_tests.rs"]
mod tests;
