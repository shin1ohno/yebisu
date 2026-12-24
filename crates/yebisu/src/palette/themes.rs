//! The terminal themes as rows of the palette's search (herdr-app #1093).
//! Every theme yebisu has applies at once, so every row does something.
use super::model::{Selection, score, selections};
use crate::{
    actions::Action,
    app::Smoke,
    shell::style::{color, metric, tint},
    theme_picker::{Palette, SUPPORTED},
};
use gpui::{prelude::*, *};

fn label(palette: Palette) -> String {
    format!("Theme: {}", palette.label())
}

impl Smoke {
    /// The themes `query` finds; none while the settings cannot take one.
    pub(super) fn palette_themes(&self, query: &str) -> Vec<Palette> {
        let query = query.trim().to_lowercase();
        if query.is_empty() || self.settings.is_none() {
            return Vec::new();
        }
        let mut found = SUPPORTED.to_vec();
        found.retain(|palette| score(&label(*palette), "colors colours", &query) > 0);
        found
    }

    /// Everything the arrows walk through, in the order it is drawn.
    pub(super) fn palette_choices(&self, rows: &[Action], query: &str) -> Vec<Selection> {
        let themes = self.palette_themes(query).into_iter().map(Selection::Theme);
        selections(rows, query).into_iter().chain(themes).collect()
    }

    /// Applies a theme as Settings does, and closes the palette.
    pub(super) fn choose_palette_theme(
        &mut self,
        theme: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.actions.consumed.insert("enter".into());
        self.choose_local_theme(theme, cx);
        self.actions.palette.last_activation = Some(theme.key());
        self.actions.palette.activations = self.actions.palette.activations.saturating_add(1);
        self.close_palette_for(window, cx, "command");
    }

    pub(super) fn palette_theme_row(
        &self,
        theme: Palette,
        selection: Option<Selection>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let choice = Selection::Theme(theme);
        div()
            .id(theme.key())
            .debug_selector(move || format!("palette-theme-{}", theme.key()))
            .role(Role::Button)
            .aria_label(label(theme))
            .min_h(px(metric::TOUCH))
            .px_4()
            .py_2()
            .flex()
            .justify_between()
            .gap_2()
            .when(selection == Some(choice), |row| {
                row.bg(Rgba::from(tint::SELECTED))
            })
            .text_color(rgb(color::TEXT))
            .child(label(theme))
            .children((self.local_theme == theme).then_some("In use"))
            .on_click(cx.listener(move |this, _, window, cx| {
                if let Some(session) = this.actions.palette.session.as_mut() {
                    session.selected = Some(choice);
                }
                this.activate_palette(window, cx);
                cx.notify();
            }))
            .into_any_element()
    }
}
