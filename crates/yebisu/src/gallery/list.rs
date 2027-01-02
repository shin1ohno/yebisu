//! The list: search, kinds, and the rows of the host.
use super::{
    Gallery, GalleryEvent,
    look::Look,
    parts::{self, Tone},
    shelf::{Filter, Wanted},
    words,
};
use crate::shell::{
    style::{metric, radius, text, weight},
    text_size::TextPoints as _,
};
use gpui::{
    AnyElement, Context, Role, SharedString, Toggled, Window, div, prelude::*, px, rgb,
    uniform_list,
};
use std::ops::Range;
use yebisu_scene_wire::GalleryItem;

/// Three lines of text and the space around them.
pub(super) const ROW: f32 = 76.0;

impl Gallery {
    pub(super) fn render_list(&mut self, look: &Look, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(px(metric::INLINE_GAP))
                    .p(px(metric::INSET))
                    .child(div().relative().child(self.search.clone()).children(
                        crate::qa_ax::mark(crate::qa_ax::ids::GALLERY_SEARCH, super::SEARCH),
                    ))
                    .child(self.render_kinds(look, cx)),
            )
            .children(self.render_line(look, cx))
            .child(self.render_rows(look, cx))
            .into_any_element()
    }

    fn render_kinds(&self, look: &Look, cx: &mut Context<Self>) -> AnyElement {
        let chosen = self.model.shelf.wanted().filter;
        let kinds = Filter::EVERY.map(|filter| {
            let (label, is_chosen) = (filter.label(), filter == chosen);
            let id = SharedString::from(format!("gallery-kind-{label}"));
            let selector = id.to_string();
            div()
                .id(id)
                .debug_selector(move || selector.clone())
                .role(Role::RadioButton)
                .aria_label(label)
                .aria_toggled(if is_chosen {
                    Toggled::True
                } else {
                    Toggled::False
                })
                .flex_1()
                .min_w(px(metric::TOUCH))
                .h(px(metric::TOUCH))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(radius::RAIL_ITEM))
                .text_color(rgb(if is_chosen { look.text } else { look.muted }))
                .when(is_chosen, |kind| {
                    kind.bg(rgb(look.raised)).font_weight(weight::SEMIBOLD)
                })
                .child(label)
                .on_click(cx.listener(move |this, _, window, cx| {
                    let words = this.model.shelf.wanted().words.clone();
                    this.focus.focus(window, cx);
                    this.want(Wanted { filter, words }, cx);
                }))
                .into_any_element()
        });
        div()
            .id("gallery-kinds")
            .debug_selector(|| "gallery-kinds".into())
            .role(Role::RadioGroup)
            .aria_label("Kind")
            .flex()
            .rounded(px(radius::CONTROL))
            .bg(rgb(look.field))
            .children(kinds)
            .into_any_element()
    }

    /// What is wrong with what the rows show, above them. With no rows it is in
    /// their place instead.
    fn render_line(&self, look: &Look, cx: &mut Context<Self>) -> Option<AnyElement> {
        let shelf = &self.model.shelf;
        let has_rows = shelf.rows().is_some_and(|rows| rows > 0);
        let is_online = self.model.is_online();
        let mut lines = Vec::new();
        if has_rows || is_online {
            lines.extend(self.trouble(look, cx));
        }
        match shelf.failed() {
            // Nothing newer can come now.
            _ if has_rows && !is_online => {}
            Some(why) if has_rows => lines.push(self.failed(why, look, cx)),
            _ if !shelf.stale.is_empty() => {
                let words = [format!(
                    "{} could not get a newer list. This one is of {}.",
                    self.host, shelf.stale
                )];
                let title = "An older list";
                let line = parts::notes("gallery-stale", title, words, look.yellow);
                lines.push(line.into_any_element());
            }
            _ => {}
        }
        (!lines.is_empty()).then(|| {
            div()
                .flex_none()
                .flex()
                .flex_col()
                .gap(px(metric::INLINE_GAP))
                .px(px(metric::INSET))
                .pb(px(metric::INSET))
                .children(lines)
                .into_any_element()
        })
    }

    /// What is wrong with the link, or with the window behind it.
    pub(super) fn trouble(&self, look: &Look, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.model.is_online() {
            return Some(self.offline(look, cx));
        }
        // The link stands and the host gave its window up. It starts that again for
        // the next client only, and nothing here dials by itself.
        self.line.said.as_ref()?;
        let title = "The host's window has stopped.";
        Some(self.try_again("gallery-window", title, true, look, cx))
    }

    fn offline(&self, look: &Look, cx: &mut Context<Self>) -> AnyElement {
        let words = self.line.trouble.clone();
        let words = words.unwrap_or_else(|| format!("Connecting to {}…", self.host).into());
        self.try_again("gallery-offline", words, self.line.again, look, cx)
    }

    /// The same words and the same way out as on the card over the window.
    fn try_again(
        &self,
        id: &'static str,
        title: impl Into<SharedString>,
        again: bool,
        look: &Look,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let said = self.line.said.as_ref();
        let said = said.map(|said| format!("The host says: {said}"));
        let retry = again.then(|| {
            div().flex().child(
                parts::button("gallery-dial", "Try Again", Tone::Usual, true, look)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(GalleryEvent::Retry))),
            )
        });
        parts::notes(id, title, said, look.yellow)
            .children(retry)
            .into_any_element()
    }

    fn failed(&self, why: &str, look: &Look, cx: &mut Context<Self>) -> AnyElement {
        let title = format!("{} has no list to show.", self.host);
        let words = [format!("The host says: {why}")];
        parts::notes("gallery-failed", title, words, look.red)
            .child(div().flex().child(
                parts::button("gallery-again", "Try Again", Tone::Usual, true, look).on_click(
                    cx.listener(|this, _, window, cx| {
                        this.change(window, cx, |model| model.shelf.retry());
                    }),
                ),
            ))
            .into_any_element()
    }

    /// The rows, or what there is instead of them.
    fn render_rows(&mut self, look: &Look, cx: &mut Context<Self>) -> AnyElement {
        let shelf = &self.model.shelf;
        let instead = match shelf.rows() {
            Some(0) if shelf.is_current() && self.model.is_online() => {
                parts::sentences("gallery-empty", &[self.nothing()])
            }
            Some(rows) if rows > 0 => return self.render_uniform(rows, look, cx),
            _ if !self.model.is_online() => self.offline(look, cx),
            _ => match shelf.failed() {
                Some(why) => self.failed(why, look, cx),
                None => div()
                    .id("gallery-waits")
                    .debug_selector(|| "gallery-waits".into())
                    .role(Role::Status)
                    .text_color(rgb(look.muted))
                    .child(format!(
                        "Asking {} for its gallery. The first time can take a minute.",
                        self.host
                    ))
                    .into_any_element(),
            },
        };
        div()
            .flex_1()
            .min_h_0()
            .p(px(metric::SIDE))
            .child(instead)
            .into_any_element()
    }

    /// Why there are no rows although the host answered.
    fn nothing(&self) -> String {
        let Wanted { filter, words } = self.model.shelf.wanted();
        let kind = match filter {
            Filter::All => "entries",
            Filter::Layouts => "layouts",
            Filter::Mods => "mods",
            Filter::Installed => "installed entries",
        };
        if !words.is_empty() {
            return format!("There are no {kind} with “{}”.", words::line(words));
        }
        match filter {
            Filter::Installed => format!("Nothing is installed on {}.", self.host),
            _ => format!("The gallery of {} has no {kind}.", self.host),
        }
    }

    fn render_uniform(&self, rows: usize, look: &Look, cx: &mut Context<Self>) -> AnyElement {
        let is_dim = !self.model.is_online() || !self.model.shelf.is_current();
        let look = *look;
        let list = uniform_list(
            "gallery-rows",
            rows,
            cx.processor(move |this, range: Range<usize>, _: &mut Window, cx| {
                // GPUI also draws the first row alone, to measure it.
                let is_measured = range == (0..1) && rows > 1;
                if !is_measured && this.model.shelf.see(range.clone()) {
                    this.ask(cx);
                }
                let row = |row| this.render_row(row, rows, &look, cx);
                range.map(row).collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.rows)
        .size_full();
        div()
            .id("gallery-list")
            .debug_selector(|| "gallery-list".into())
            .role(Role::ListBox)
            .aria_label("Entries")
            .aria_size_of_set(rows)
            .relative()
            .flex_1()
            .min_h_0()
            .when(is_dim, |list| list.opacity(0.55))
            .child(list)
            .child(self.rows_thumb.thumb())
            .into_any_element()
    }

    fn render_row(
        &self,
        row: usize,
        rows: usize,
        look: &Look,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let item = self.model.shelf.row(row);
        let entry = self.model.entry.as_ref();
        let is_chosen = item
            .zip(entry)
            .is_some_and(|(item, entry)| item.key == entry.item.key);
        let line = div()
            .id(("gallery-row", row))
            .debug_selector(move || format!("gallery-row-{row}"))
            .role(Role::ListBoxOption)
            .aria_position_in_set(row + 1)
            .aria_size_of_set(rows)
            .aria_selected(is_chosen)
            .relative()
            .h(px(ROW))
            .w_full()
            .px(px(metric::SIDE))
            .flex()
            .flex_col()
            .justify_center()
            .border_b_1()
            .border_color(rgb(look.line))
            .when(is_chosen, |line| line.bg(look.chosen()));
        let Some(item) = item else {
            // The host has not sent it yet.
            return line
                .aria_label("Loading")
                .child(div().text_color(rgb(look.muted)).child("…"))
                .into_any_element();
        };
        let chosen = item.clone();
        let mark = (row == 0)
            .then(|| crate::qa_ax::mark(crate::qa_ax::ids::GALLERY_ROW, item.name.clone()))
            .flatten();
        line.aria_label(words::spoken(item, self.model.shelf.stopped))
            .children(self.row_text(item, look))
            .on_click(cx.listener(move |this, _, window, cx| {
                let item = chosen.clone();
                this.page_thumb = Default::default();
                this.change(window, cx, |model| model.select(item));
            }))
            .children(mark)
            .into_any_element()
    }

    fn row_text(&self, item: &GalleryItem, look: &Look) -> [AnyElement; 3] {
        let state = words::state(item, self.model.shelf.stopped);
        let ink = match state {
            Some("Stopped" | "Update") => look.yellow,
            _ => look.green,
        };
        let stars = (item.stars > 0).then(|| format!(" · ★ {}", item.stars));
        let second = |words: String| {
            div()
                .truncate()
                .text_points(text::SECONDARY)
                .text_color(rgb(look.muted))
                .child(words)
                .into_any_element()
        };
        let name = div()
            .flex()
            .gap(px(metric::INLINE_GAP))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_points(text::NAME)
                    .font_weight(weight::SEMIBOLD)
                    .child(item.name.clone()),
            )
            .children(state.map(|state| {
                div()
                    .flex_none()
                    .text_points(text::SECONDARY)
                    .text_color(rgb(ink))
                    .child(state)
            }))
            .into_any_element();
        [
            name,
            second(format!(
                "{}{}",
                words::origin(item),
                stars.unwrap_or_default()
            )),
            second(item.summary.clone()),
        ]
    }
}
