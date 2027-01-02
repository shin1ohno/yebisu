//! Lines of a file with their numbers, drawn only where they are
//! seen. A tap selects a line and a second tap the lines up to it; a pointer
//! dragged over text selects characters.
use super::Page;
use crate::{
    app::Smoke,
    host_files::{
        lexer::{Colour, Colours},
        preview::Source,
        selection::{Place, Selection},
    },
    shell::{
        style::{color, metric, text, tint},
        text_size::{TextPoints as _, drawn},
    },
};
use gpui::{
    AnyElement, Context, HighlightStyle, ListHorizontalSizingBehavior, MouseButton, MouseMoveEvent,
    Rgba, StyledText, UniformList, combine_highlights, div, prelude::*, px, rgb, uniform_list,
};
use std::{ops::Range, sync::Arc};

/// A line's height, in body text heights.
pub(super) const LINE: f32 = 1.5;

fn looks(colours: &Colours) -> impl Iterator<Item = (Range<usize>, HighlightStyle)> + '_ {
    colours.iter().map(|(range, colour)| {
        let shown = match colour {
            Colour::Comment => color::MUTED,
            Colour::Keyword => color::ACCENT,
            Colour::Name | Colour::Number => color::YELLOW,
            Colour::Text => color::GREEN,
        };
        (range.clone(), rgb(shown).into())
    })
}

/// A line of code in its colours.
pub(super) fn coloured(line: &str, colours: &Colours) -> StyledText {
    StyledText::new(line.to_owned()).with_highlights(looks(colours))
}

/// One line to draw.
struct Row<'a> {
    index: usize,
    /// Its number.
    beside: String,
    /// The line the path named.
    marked: bool,
    text: &'a str,
    colours: &'a Colours,
}

pub(super) fn source(
    page: &Page,
    source: &Arc<Source>,
    family: &str,
    cx: &mut Context<Smoke>,
) -> AnyElement {
    let digits = source.lines.len().to_string().len();
    let lines = source.clone();
    let marked = page.line;
    let list = uniform_list(
        "files-lines",
        source.lines.len(),
        cx.processor(move |this, range: Range<usize>, _, cx| {
            let selection = this.files_selection();
            let row = |index: usize| {
                Some(Row {
                    index,
                    beside: format!("{:>digits$}", index + 1),
                    marked: marked == Some(index),
                    text: lines.lines.get(index)?,
                    colours: lines.colours.get(index)?,
                })
            };
            let rows = range.filter_map(row);
            rows.map(|row| line(row, selection, cx)).collect::<Vec<_>>()
        }),
    );
    let widest = widest(source.lines.iter().map(String::len));
    framed(page, list, widest, family)
}

fn widest(lengths: impl Iterator<Item = usize>) -> Option<usize> {
    let longest = lengths.enumerate().max_by_key(|(_, length)| *length);
    longest.map(|(index, _)| index)
}

fn framed(page: &Page, list: UniformList, widest: Option<usize>, family: &str) -> AnyElement {
    list.debug_selector(|| "files-lines".into())
        .with_width_from_item(widest)
        .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
        .track_scroll(&page.lines)
        .size_full()
        .px(px(metric::SIDE))
        .text_points(text::BASE)
        .font_family(family.to_owned())
        .into_any_element()
}

fn line(row: Row<'_>, selection: Option<Selection>, cx: &mut Context<Smoke>) -> AnyElement {
    let index = row.index;
    let selected = selection
        .and_then(|selection| selection.on(index, row.text.len()))
        .map(|range| {
            let look = HighlightStyle {
                background_color: Some(Rgba::from(tint::SELECTION).into()),
                ..HighlightStyle::default()
            };
            (range, look)
        });
    let shown = StyledText::new(row.text.to_owned())
        .with_highlights(combine_highlights(looks(row.colours), selected));
    let layout = shown.layout().clone();
    let place = move |position| Place {
        line: index,
        byte: layout
            .index_for_position(position)
            .unwrap_or_else(|nearest| nearest),
    };
    let moved = place.clone();
    div()
        .id(("files-line", index))
        .debug_selector(move || format!("files-line-{index}"))
        .when(row.marked, |line| line.bg(Rgba::from(tint::SELECTED)))
        .flex()
        .min_w_full()
        .h(drawn(text::BASE * LINE))
        .whitespace_nowrap()
        .child(
            div()
                .flex_none()
                .pr(px(metric::GAP))
                .text_color(rgb(color::MUTED))
                .when(row.marked, |number| {
                    number.debug_selector(|| "files-line-marked".into())
                })
                .child(row.beside),
        )
        .child(
            div()
                .debug_selector(move || format!("files-text-{index}"))
                .child(shown),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &gpui::MouseDownEvent, _, _| {
                this.files_press(place(event.position));
            }),
        )
        .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
            if event.dragging() {
                this.files_drag(moved(event.position), cx);
            }
        }))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(move |this, _, _, cx| this.files_release(index, cx)),
        )
        .into_any_element()
}

impl Smoke {
    fn files_page(&mut self) -> Option<&mut Page> {
        self.shell.files_sheet.sheet.as_mut()?.pages.last_mut()
    }

    fn files_selection(&self) -> Option<Selection> {
        let sheet = self.shell.files_sheet.sheet.as_ref()?;
        sheet.pages.last()?.selection
    }

    fn files_press(&mut self, place: Place) {
        if let Some(page) = self.files_page() {
            page.pressed = Some(place);
            page.dragged = false;
        }
    }

    /// The pointer moved to `to` with its button down.
    fn files_drag(&mut self, to: Place, cx: &mut Context<Self>) {
        if let Some(page) = self.files_page()
            && let Some(from) = page.pressed
            && (page.dragged || from != to)
        {
            page.selection = Some(Selection::between(from, to));
            page.dragged = true;
            cx.notify();
        }
    }

    /// The press ended on line `line`: a tap when it selected nothing.
    fn files_release(&mut self, line: usize, cx: &mut Context<Self>) {
        let Some(page) = self.files_page() else {
            return;
        };
        let dragged = std::mem::take(&mut page.dragged);
        if page.pressed.take().is_some() && !dragged {
            page.selection = Selection::tapped(page.selection, line);
            cx.notify();
        }
    }
}
