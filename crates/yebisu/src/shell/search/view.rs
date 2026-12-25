//! What the search panel draws: the title and Cancel, the field, how much it
//! found, and the rows or what to do without any.
use super::{
    CANCEL, CANCEL_LABEL, Dismissal, PLACEHOLDER, Presentation, TITLE,
    results::{self, SearchEmpty, SearchItem, SearchResults},
};
use crate::{
    app::Smoke,
    input_port::{InputField, field::Look, world::field},
    qa_ax::{self, ids},
    shell::{
        sidebar::icons::Icon,
        style::{color, metric, radius, shadow, text, tint, weight},
        text_size::TextPoints as _,
    },
};
use gpui::{
    AnyElement, Bounds, Context, ElementId, MouseButton, Pixels, Rgba, Role, Window, div, point,
    prelude::*, px, rgb, size,
};

pub(crate) const POPOVER_WIDTH: f32 = 360.;
pub(crate) const POPOVER_HEIGHT: f32 = 560.;
/// The panel keeps this distance from the window's edges and the keyboard.
const MARGIN: f32 = 12.;
const FIELD_HEIGHT: f32 = 36.;
/// The status and the message keep their lines when they are empty, so the
/// rows stay where they are.
const LINE_HEIGHT: f32 = 20.;

/// Where the panel goes in `usable` (left, top, width and height without the
/// safe areas and the keyboard). A popover is centered on `anchor`, inside.
pub(crate) fn panel_bounds(
    presentation: Presentation,
    anchor: Bounds<Pixels>,
    (left, top, width, height): (f32, f32, f32, f32),
) -> Bounds<Pixels> {
    let (x, y, wide, tall) = match presentation {
        Presentation::Sheet => (left, top + MARGIN, width, height - MARGIN),
        Presentation::Popover => {
            let wide = POPOVER_WIDTH.min(width - 2. * MARGIN);
            let tall = POPOVER_HEIGHT.min(height - 2. * MARGIN);
            let center = anchor.center();
            let inside = |at: f32, length: f32, start: f32, room: f32| {
                (at - length / 2.)
                    .min(start + room - MARGIN - length)
                    .max(start + MARGIN)
            };
            (
                inside(f32::from(center.x), wide, left, width),
                inside(f32::from(center.y), tall, top, height),
                wide,
                tall,
            )
        }
    };
    Bounds::new(
        point(px(x), px(y)),
        size(px(wide.max(0.)), px(tall.max(0.))),
    )
}

impl Smoke {
    /// The panel over everything but a sheet, or `None` while it is closed.
    pub(crate) fn render_search(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let presentation = self.search_presentation(window);
        let session = self.shell.search.session.as_mut()?;
        session.presentation = presentation;
        let (message, scroll) = (session.message, session.scroll.clone());
        let anchor = self.shell.search.anchor.get().unwrap_or(session.anchor);
        let bounds = panel_bounds(presentation, anchor, self.palette_usable_viewport(window));
        let query = self.sidebar_filter().to_owned();
        let shown = results::build(self, &query);
        let status = shown.status.clone();
        let panel = div()
            .id("search-panel")
            .debug_selector(|| "search-panel".into())
            .role(Role::Dialog)
            .aria_label(TITLE)
            // Nothing behind the panel is there for VoiceOver.
            .a11y_synthetic_children(|builder| builder.parent_node().set_modal())
            .absolute()
            .left(bounds.origin.x)
            .top(bounds.origin.y)
            .w(bounds.size.width)
            .h(bounds.size.height)
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(rgb(color::RAISED))
            .text_color(rgb(color::TEXT))
            .shadow(vec![shadow::POPOVER.box_shadow()])
            .map(|panel| match presentation {
                Presentation::Popover => panel.rounded(px(radius::POPOVER)),
                Presentation::Sheet => panel.rounded_t(px(radius::SHEET)),
            })
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(self.search_header(cx))
            .child(self.search_field(cx))
            .child(search_line("search-status", Some(status), color::MUTED))
            .child(search_line(
                "search-message",
                message.map(str::to_owned),
                color::RED,
            ))
            .child(
                div()
                    .id("search-results")
                    .debug_selector(|| "search-results".into())
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .children(qa_ax::mark(ids::SEARCH_RESULTS, "Search results"))
                    .children(self.search_rows(shown, cx)),
            );
        Some(
            div()
                .id("search-backdrop")
                .debug_selector(|| "search-backdrop".into())
                .absolute()
                .inset_0()
                .occlude()
                .when(presentation == Presentation::Sheet, |backdrop| {
                    backdrop.bg::<Rgba>(tint::SHEET_SCRIM.into())
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        this.close_search(Dismissal::OutsideTap, window, cx);
                        cx.stop_propagation();
                    }),
                )
                .on_scroll(|_, _, cx| cx.stop_propagation())
                .child(panel)
                .into_any_element(),
        )
    }

    fn search_header(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .pl(px(metric::SIDE))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_points(text::SHEET_TITLE)
                    .child(TITLE),
            )
            .child(
                div()
                    .id("search-cancel")
                    .debug_selector(|| "search-cancel".into())
                    .relative()
                    .role(Role::Button)
                    .aria_label(CANCEL_LABEL)
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(px(metric::TOUCH))
                    .px(px(metric::SIDE))
                    .text_points(text::SHEET_TITLE)
                    .text_color(rgb(color::ACCENT))
                    .child(CANCEL)
                    .children(qa_ax::mark(ids::SEARCH_CANCEL, CANCEL_LABEL))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_search(Dismissal::Cancel, window, cx);
                    })),
            )
            .into_any_element()
    }

    fn search_field(&self, cx: &mut Context<Self>) -> AnyElement {
        let typed = self.field_text(field::SEARCH).unwrap_or_default();
        let look = Look {
            placeholder: PLACEHOLDER,
            ..Look::default()
        };
        let clear = (!typed.is_empty()).then(|| {
            div()
                .id("search-field-clear")
                .debug_selector(|| "search-field-clear".into())
                .role(Role::Button)
                .aria_label("Clear text")
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(FIELD_HEIGHT))
                .icon_points(text::SHEET_TITLE)
                .text_color(rgb(color::MUTED))
                .child("×")
                .on_click(cx.listener(|this, _, window, cx| this.clear_search(window, cx)))
        });
        div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(FIELD_HEIGHT))
            .mx(px(metric::SIDE))
            .pl(px(metric::SMALL_INSET))
            .gap(px(metric::TIGHT_GAP))
            .rounded(px(radius::CONTROL))
            .bg(rgb(color::BACKGROUND))
            .child(Icon::Search.draw(color::MUTED))
            .child(
                InputField::new(field::SEARCH, "search-field", look)
                    .render(cx)
                    .relative()
                    .role(Role::SearchInput)
                    .aria_label(PLACEHOLDER)
                    .aria_value(typed.to_owned())
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .children(qa_ax::mark(ids::SEARCH_FIELD, PLACEHOLDER)),
            )
            .children(clear)
            .into_any_element()
    }

    fn search_rows(&self, shown: SearchResults, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if let Some(empty) = shown.empty {
            return vec![search_empty(empty, cx)];
        }
        let mut rows = Vec::new();
        let mut index = 0;
        for section in shown.sections {
            rows.push(
                div()
                    .id(section.title)
                    .role(Role::Heading)
                    .aria_label(section.title)
                    .flex()
                    .items_center()
                    .h(px(metric::HEADING_ROW))
                    .px(px(metric::SIDE))
                    .text_points(text::SMALL)
                    .font_weight(weight::SEMIBOLD)
                    .text_color(rgb(color::MUTED))
                    .child(section.title)
                    .into_any_element(),
            );
            for item in section.items {
                rows.push(search_row(index, item, cx));
                index += 1;
            }
        }
        rows
    }
}

fn search_line(id: &'static str, line: Option<String>, ink: u32) -> AnyElement {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .flex_none()
        .h(px(LINE_HEIGHT))
        .mt(px(if id == "search-status" { 6. } else { 0. }))
        .px(px(metric::SIDE))
        .truncate()
        .text_points(text::SECONDARY)
        .text_color(rgb(ink))
        .when_some(line, |line, said| {
            line.role(Role::Status).aria_label(said.clone()).child(said)
        })
        .into_any_element()
}

fn search_row(index: usize, item: SearchItem, cx: &mut Context<Smoke>) -> AnyElement {
    let name = format!("search-row-{}", item.title);
    let target = item.target;
    div()
        .id(ElementId::NamedInteger("search-row".into(), index as u64))
        .debug_selector(move || name)
        .relative()
        .role(Role::Button)
        .aria_label(item.accessibility_label)
        .flex()
        .items_center()
        .gap(px(metric::INLINE_GAP))
        .min_h(px(metric::TOUCH))
        .px(px(metric::INSET))
        .border_b_1()
        .border_color(rgb(color::SEPARATOR))
        .child(
            div()
                .flex_none()
                .size(px(metric::DOT))
                .rounded_full()
                .bg(rgb(item.dot)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().truncate().text_points(text::BASE).child(item.title))
                .child(
                    div()
                        .truncate()
                        .text_points(text::SECONDARY)
                        .text_color(rgb(color::MUTED))
                        .child(item.detail),
                ),
        )
        .when(index == 0, |row| {
            row.children(qa_ax::mark(ids::SEARCH_ROW_FIRST, "First result"))
        })
        .on_click(cx.listener(move |this, _, window, cx| {
            this.open_search_row(&target, window, cx);
        }))
        .into_any_element()
}

fn search_empty(empty: SearchEmpty, cx: &mut Context<Smoke>) -> AnyElement {
    div()
        .px(px(metric::SIDE))
        .pt(px(metric::SIDE))
        .child(
            div()
                .text_points(text::BASE)
                .text_color(rgb(color::MUTED))
                .child(empty.message),
        )
        .child(
            div()
                .id("search-clear")
                .debug_selector(|| "search-clear".into())
                .relative()
                .role(Role::Button)
                .aria_label(empty.clear_label)
                .flex()
                .items_center()
                .h(px(metric::TOUCH))
                .text_points(text::SHEET_TITLE)
                .text_color(rgb(color::ACCENT))
                .child(empty.clear_label)
                .children(qa_ax::mark(ids::SEARCH_CLEAR, empty.clear_label))
                .on_click(cx.listener(|this, _, window, cx| this.clear_search(window, cx))),
        )
        .into_any_element()
}
