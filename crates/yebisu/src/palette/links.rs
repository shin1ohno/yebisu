//! The links on the screen as palette rows (parity #590): after the commands,
//! under LINKS ON SCREEN, and found by "open link", their text or address.
//! The list is read once, when the palette opens. A row shows the whole
//! address, and choosing it opens exactly that, whatever the screen shows by
//! then.
use super::model::{Selection, matches_words};
use crate::{
    app::Smoke,
    shell::style::{color, metric, tint},
    terminal_links::{ScreenLink, menu::drawn},
};
use gpui::{prelude::*, *};

const HEADING: &str = "LINKS ON SCREEN";

/// The links `query` finds, in screen order; all of them without one.
pub(super) fn found(links: &[ScreenLink], query: &str) -> Vec<Selection> {
    let query = query.trim().to_lowercase();
    links
        .iter()
        .enumerate()
        .filter(|(_, link)| {
            let label = link.label.as_deref().unwrap_or_default();
            query.is_empty() || matches_words(&format!("Open Link {label} {}", link.url), &query)
        })
        .filter_map(|(index, _)| u16::try_from(index).ok().map(Selection::Link))
        .collect()
}

impl Smoke {
    pub(super) fn palette_links(&self) -> &[ScreenLink] {
        self.actions
            .palette
            .session
            .as_ref()
            .map_or(&[], |session| session.links.as_slice())
    }

    /// Every row Up, Down and Return reach for `query`, in drawn order.
    pub(super) fn palette_choices(&self, query: &str) -> Vec<Selection> {
        let mut choices = super::controller::selections(&self.palette_catalog(), query);
        let panels = super::model::panels(&self.palette_panels(), query);
        choices.extend(panels.into_iter().map(Selection::Panel));
        choices.extend(found(self.palette_links(), query));
        choices
    }

    /// Opens the chosen link and closes the palette.
    pub(super) fn open_palette_link(
        &mut self,
        index: u16,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(link) = self.palette_links().get(usize::from(index)).cloned() else {
            return;
        };
        self.actions.consumed.insert("enter".into());
        self.close_palette_for(window, cx, "link");
        self.terminal.url_actions.repeat.take();
        self.open_web_link(&link.url, None, link.machine.as_deref(), cx);
    }

    /// The link rows for `query`, under their heading when it is empty.
    pub(super) fn palette_link_rows(
        &self,
        query: &str,
        selection: Option<Selection>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let links = self.palette_links();
        let mut rows = Vec::new();
        for choice in found(links, query) {
            let Selection::Link(index) = choice else {
                continue;
            };
            let Some(link) = links.get(usize::from(index)) else {
                continue;
            };
            if rows.is_empty() && query.trim().is_empty() {
                rows.push(
                    div()
                        .px_4()
                        .py_2()
                        .text_color(rgb(color::MUTED))
                        .child(HEADING)
                        .into_any_element(),
                );
            }
            let address = match &link.machine {
                Some(machine) => format!("{} · {machine}", drawn(&link.url)),
                None => drawn(&link.url),
            };
            rows.push(
                div()
                    .id(("palette-link", usize::from(index)))
                    .debug_selector(move || format!("palette-link-{index}"))
                    .role(Role::Button)
                    .aria_label(format!("Open Link {address}"))
                    .min_h(px(metric::TOUCH))
                    .px_4()
                    .py_2()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .whitespace_normal()
                    .when(selection == Some(choice), |row| {
                        row.bg(Rgba::from(tint::SELECTED))
                    })
                    .children(link.label.as_deref().map(drawn))
                    .child(
                        div()
                            .when(link.label.is_some(), |row| {
                                row.text_color(rgb(color::MUTED))
                            })
                            .child(address),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(session) = this.actions.palette.session.as_mut() {
                            session.selected = Some(choice);
                        }
                        this.activate_palette(window, cx);
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        rows
    }
}
