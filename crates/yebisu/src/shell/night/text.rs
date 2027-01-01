//! A recording as text: what a terminal showed, line by line, or an imported
//! session record, which has no screens. It opens around a place, with the
//! words marked.
use super::{
    cover::{self, Area, Way},
    feed::Book,
    parts, status, words,
};
use crate::{
    app::Smoke,
    qa_ax::{self, ids},
    recordings::pages::{Page, Turn},
    shell::{
        scroll_indicator::ScrollIndicator,
        style::{color, metric, text, tint},
        text_size::TextPoints as _,
    },
};
use gpui::{
    AnyElement, Context, FontWeight, HighlightStyle, Rgba, StyledText, div, prelude::*, px, rgb,
};
use std::{ops::Range, sync::Arc};
use yebisu_recall::model::Origin;

const TIME: f32 = 64.;
/// Points that an arrow key scrolls.
const LINES: i16 = 60;
/// Lines above the one that was looked for.
const LEAD: usize = 6;
/// Characters of one line at most. An imported record has whole answers in one.
const MAX_LINE: usize = 8_000;

/// A whole line as drawn, and where its mark is in it.
fn marked_line(text: &str, range: Range<usize>) -> (String, Range<usize>) {
    let part = |range: Range<usize>| words::clean_to(text.get(range).unwrap_or(""), MAX_LINE);
    let mut line = part(0..range.start);
    let from = line.len();
    line.push_str(&part(range.clone()));
    let to = line.len();
    line.push_str(&part(range.end..text.len()));
    (line, from..to)
}

pub(super) struct TextView {
    book: Book,
    page: Option<Arc<Page>>,
    /// The last turn, until its page came and was scrolled to.
    turn: Option<(u64, Turn)>,
    scroll: ScrollIndicator,
}

impl TextView {
    pub(super) fn new(book: Book, first: Turn) -> Self {
        let sent = book.send(first.clone());
        Self {
            book,
            page: None,
            turn: Some((sent, first)),
            scroll: ScrollIndicator::default(),
        }
    }

    pub(super) fn poll(&mut self) -> bool {
        let page = self.book.page();
        let same = match (&page, &self.page) {
            (Some(one), Some(other)) => Arc::ptr_eq(one, other),
            (None, None) => true,
            _ => false,
        };
        if same {
            return false;
        }
        self.page = page;
        let Some(page) = &self.page else { return true };
        if let Some((_, turn)) = self.turn.take_if(|(sent, _)| page.generation >= *sent) {
            let handle = self.scroll.handle();
            // The button for earlier lines is the first child.
            let line = |line: usize| line + usize::from(!page.first);
            match turn {
                Turn::Around { .. } => {
                    let marked = page.mark.as_ref().map_or(0, |(line, _)| *line);
                    handle.scroll_to_top_of_item(line(marked.saturating_sub(LEAD)));
                }
                Turn::Start | Turn::After => handle.scroll_to_top_of_item(0),
                Turn::End | Turn::Before => handle.scroll_to_bottom(),
            }
        }
        true
    }

    fn turn_to(&mut self, turn: Turn) {
        self.turn = Some((self.book.send(turn.clone()), turn));
    }

    pub(super) fn title(&self) -> String {
        self.page
            .as_ref()
            .map(|page| {
                words::clean(if page.name.is_empty() {
                    &page.address
                } else {
                    &page.name
                })
            })
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| {
                let origin = self.page.as_ref().map(|page| page.origin);
                status::unnamed(origin.unwrap_or_default()).into()
            })
    }

    pub(super) fn detail(&self) -> String {
        self.page
            .as_ref()
            .map_or_else(String::new, |page| match page.origin {
                Origin::ClaudeRecord | Origin::CodexRecord => {
                    format!("{}, without screens", status::imported(page.origin))
                }
                _ => "What the terminal showed, as text".into(),
            })
    }
}

impl Smoke {
    pub(super) fn render_text(&mut self, area: Area, cx: &mut Context<Self>) -> AnyElement {
        let view = &self.shell.night;
        let Some(super::Above::Text(text_view)) = &view.above else {
            return div().into_any_element();
        };
        let missing = |words: &'static str| {
            div()
                .id("night-text-empty")
                .debug_selector(|| "night-text-empty".into())
                .p(px(area.side()))
                .text_color(rgb(color::MUTED))
                .child(words)
                .into_any_element()
        };
        let Some(page) = &text_view.page else {
            return missing("Opening the text…");
        };
        if page.lines.is_empty() {
            return missing("No text of this recording is on this iPad.");
        }
        let zone = view.zone;
        let face = self.terminal.font.family.clone();
        let mark = HighlightStyle {
            background_color: Some(Rgba::from(tint::SELECTION).into()),
            font_weight: Some(FontWeight::BOLD),
            ..HighlightStyle::default()
        };
        let mut list = div()
            .id("night-text")
            .debug_selector(|| "night-text".into())
            .size_full()
            .overflow_y_scroll()
            .track_scroll(text_view.scroll.handle())
            .px(px(area.side()))
            .py(px(metric::GAP))
            .flex()
            .flex_col();
        if !page.first {
            list = list.child(
                parts::button("night-text-before", "Earlier lines", color::ACCENT)
                    .on_click(cx.listener(|this, _, _, cx| this.turn_page(Turn::Before, cx)))
                    .children(qa_ax::mark(ids::TEXT_BEFORE, "Earlier lines")),
            );
        }
        let mut last = String::new();
        for (index, line) in page.lines.iter().enumerate() {
            let marked = page
                .mark
                .as_ref()
                .filter(|(at, _)| *at == index)
                .map(|(_, range)| range.clone());
            let clock = zone.seconds(line.at);
            // Lines that came together have their time once.
            let time = if clock == last {
                String::new()
            } else {
                clock.clone()
            };
            last = clock;
            let words: AnyElement = match marked {
                Some(range) => {
                    let (text, range) = marked_line(&line.text, range);
                    StyledText::new(text)
                        .with_highlights([(range, mark)])
                        .into_any_element()
                }
                None => words::clean_to(&line.text, MAX_LINE).into_any_element(),
            };
            list = list.child(
                div()
                    .id(("night-line", index))
                    .debug_selector(move || format!("night-line-{index}"))
                    .flex()
                    .flex_shrink_0()
                    .gap(px(metric::INLINE_GAP))
                    .child(
                        div()
                            .w(px(TIME))
                            .flex_shrink_0()
                            .text_points(text::SMALL)
                            .text_color(rgb(color::MUTED))
                            .child(time),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_family(face.clone())
                            .child(words),
                    ),
            );
        }
        if !page.last {
            list = list.child(
                parts::button("night-text-after", "Later lines", color::ACCENT)
                    .on_click(cx.listener(|this, _, _, cx| this.turn_page(Turn::After, cx)))
                    .children(qa_ax::mark(ids::TEXT_AFTER, "Later lines")),
            );
        }
        list.child(text_view.scroll.thumb()).into_any_element()
    }

    /// Keys on a recording as text. Past the end of a page comes the next one.
    pub(super) fn text_key(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(super::Above::Text(view)) = &mut self.shell.night.above else {
            return;
        };
        let way = match key {
            "up" => Way::By(-LINES),
            "down" => Way::By(LINES),
            key => match Way::of(key) {
                Some(way) => way,
                None => return,
            },
        };
        let (first, last) = view
            .page
            .as_ref()
            .map_or((true, true), |p| (p.first, p.last));
        let moved = cover::scroll_by(view.scroll.handle(), way);
        let turn = match way {
            Way::Home if !first => Some(Turn::Start),
            Way::End if !last => Some(Turn::End),
            Way::PageUp if !moved && !first => Some(Turn::Before),
            Way::PageDown if !moved && !last => Some(Turn::After),
            Way::By(points) if !moved && points < 0 && !first => Some(Turn::Before),
            Way::By(points) if !moved && points > 0 && !last => Some(Turn::After),
            _ => None,
        };
        // A key that is held down asks once: the page is on its way.
        if let Some(turn) = turn.filter(|_| view.turn.is_none()) {
            view.turn_to(turn);
        }
        cx.notify();
    }

    fn turn_page(&mut self, turn: Turn, cx: &mut Context<Self>) {
        if let Some(super::Above::Text(view)) = &mut self.shell.night.above {
            view.turn_to(turn);
            cx.notify();
        }
    }
}

#[cfg(test)]
#[path = "text_tests.rs"]
mod tests;
