//! A text view: its blocks as boxes, its pieces as single text elements.
//! Every size follows the view's own text size, so all of it grows and
//! shrinks with the app zoom together.
use super::{pointer, table};
use crate::{
    mod_view::{
        Selection, TextView,
        markdown::{Block, Body, Document, Look, Piece, Place, Word},
    },
    shell::{
        style::{color, metric, radius, tint, weight},
        text_size,
    },
};
use gpui::{
    AnyElement, Div, ElementId, FontStyle, HighlightStyle, Pixels, SharedString, Stateful,
    StrikethroughStyle, StyledText, TextLayout, UnderlineStyle, div, prelude::*, px, relative, rgb,
    rgba,
};
use std::{cell::RefCell, ops::Range, rc::Rc};

/// The font of code, as in the terminal.
pub(super) const MONO: &str = "SauceCodePro Nerd Font Mono";
/// Lines of running text, against the text size.
const LINE: f32 = 1.5;
/// Headings 1 to 6, against the text size.
const HEADINGS: [f32; 6] = [1.6, 1.35, 1.2, 1.1, 1., 1.];
/// The space for a list item's sign, against the text size.
const GUTTER: f32 = 1.8;

/// The laid-out pieces of one text view in the frame being drawn.
pub(super) type Layouts = Rc<RefCell<Vec<(usize, TextLayout)>>>;

/// How to draw one text view.
pub(super) struct Drawing<'a> {
    pub(super) index: usize,
    pub(super) view: &'a TextView,
    /// The text size at 100% app zoom.
    pub(super) points: f32,
    /// The selection in this view.
    pub(super) selection: Option<Selection>,
    pub(super) layouts: Layouts,
}

impl Drawing<'_> {
    /// `element` with the first `blocks` blocks of the document.
    pub(super) fn draw(
        &self,
        element: Stateful<Div>,
        blocks: usize,
        pointer: Option<pointer::Pointer>,
    ) -> Stateful<Div> {
        let size = text_size::drawn(self.points);
        let document = &self.view.document;
        let shown = document.blocks.iter().take(blocks);
        let left_out = document.blocks.len() > blocks;
        let element = element
            .flex()
            .flex_col()
            .items_start()
            .min_w_0()
            .gap(size * 0.6)
            .text_size(size)
            .line_height(relative(LINE))
            .children(shown.map(|block| self.block(block, size)))
            .children(left_out.then(|| div().flex_none().child("…")));
        match pointer {
            Some(pointer) => pointer.attach(element, self),
            None => element,
        }
    }

    fn block(&self, block: &Block, size: Pixels) -> AnyElement {
        let body = self.body(&block.body, size);
        let Place {
            indent,
            quote,
            marker,
        } = &block.place;
        if *indent == 0 && *quote == 0 && marker.is_none() {
            return body;
        }
        let bar = || {
            div()
                .flex_none()
                .w(px(metric::CURRENT_LINE))
                .mr(px(metric::INLINE_GAP))
                .bg(rgb(color::SLATE))
        };
        let sign = marker.as_ref().map(|marker| {
            div()
                .flex_none()
                .whitespace_nowrap()
                .text_color(rgb(color::MUTED))
                .child(marker.clone())
        });
        let depth = f32::from((*indent).max(u8::from(marker.is_some())));
        div()
            .flex()
            .flex_none()
            .w_full()
            .children((0..*quote).map(|_| bar()))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .justify_end()
                    .min_w(size * GUTTER * depth)
                    .pr(size * 0.5)
                    .children(sign),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .items_start()
                    .min_w_0()
                    .child(body),
            )
            .into_any_element()
    }

    fn body(&self, body: &Body, size: Pixels) -> AnyElement {
        match body {
            Body::Text(piece) => self.piece(*piece).max_w_full().into_any_element(),
            Body::Heading { level, piece } => {
                let place = usize::from(level.saturating_sub(1));
                let scale = HEADINGS.get(place).copied().unwrap_or(1.);
                self.piece(*piece)
                    .max_w_full()
                    .text_size(size * scale)
                    .font_weight(weight::BOLD)
                    .into_any_element()
            }
            Body::Code { piece, boxed, .. } => {
                let (index, piece) = (self.index, *piece);
                // A long line scrolls inside the block; a scroll up or down
                // is the page's.
                scroller(("mod-code", piece))
                    .debug_selector(move || format!("mod-code-{index}-{piece}"))
                    .when(*boxed, |code| {
                        code.p(px(metric::SMALL_INSET))
                            .rounded(radius::of(radius::CONTROL))
                            .bg(rgb(color::RAISED))
                    })
                    .child(self.piece(piece).font_family(MONO).whitespace_nowrap())
                    .into_any_element()
            }
            Body::Table {
                first,
                columns,
                align,
                ..
            } => scroller(("mod-table", *first))
                .child(table::Table::new(self, *first, *columns, body, align))
                .into_any_element(),
            Body::Rule => div()
                .flex_none()
                .w_full()
                .h(px(metric::LINE))
                .bg(rgb(color::SEPARATOR))
                .into_any_element(),
        }
    }

    fn piece(&self, index: usize) -> Div {
        let node = self.index;
        let cell = div()
            .flex_none()
            .debug_selector(move || format!("mod-text-{node}-{index}"));
        let Some(piece) = self.view.document.pieces.get(index) else {
            return cell;
        };
        let looks = looks(piece, self.selected(index, piece));
        let mono: Vec<_> = looks
            .iter()
            .filter(|look| look.mono)
            .map(|look| (look.range.clone(), SharedString::from(MONO)))
            .collect();
        let text = StyledText::new(piece.text.clone())
            .with_highlights(looks.into_iter().map(|look| (look.range, look.style)))
            .with_font_family_overrides(mono);
        self.layouts
            .borrow_mut()
            .push((index, text.layout().clone()));
        cell.child(text)
    }

    pub(super) fn selected(&self, index: usize, piece: &Piece) -> Option<Range<usize>> {
        self.selection?.within(index, piece.text.len())
    }

    pub(super) fn document(&self) -> &std::sync::Arc<Document> {
        &self.view.document
    }
}

/// A box as wide as the view that scrolls sideways only.
fn scroller(id: impl Into<ElementId>) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_start()
        .w_full()
        .overflow_x_scroll()
        .restrict_scroll_to_axis()
}

/// One part of a piece as GPUI draws it.
pub(super) struct Drawn {
    pub(super) range: Range<usize>,
    pub(super) style: HighlightStyle,
    pub(super) mono: bool,
}

/// The parts of `piece`, cut again where the selection starts and ends.
pub(super) fn looks(piece: &Piece, selected: Option<Range<usize>>) -> Vec<Drawn> {
    let selected = selected.unwrap_or_default();
    let mut drawn = Vec::with_capacity(piece.parts.len() + 2);
    for (range, look) in piece.ranges() {
        let from = selected.start.clamp(range.start, range.end);
        let to = selected.end.clamp(from, range.end);
        for (part, over) in [
            (range.start..from, false),
            (from..to, true),
            (to..range.end, false),
        ] {
            if part.is_empty() {
                continue;
            }
            let mut style = style(look);
            if over {
                style.background_color = Some(tint::SELECTION.into());
            }
            drawn.push(Drawn {
                range: part,
                style,
                mono: look.code,
            });
        }
    }
    drawn
}

fn style(look: Look) -> HighlightStyle {
    let line = px(metric::LINE);
    let color = if look.link.is_some() {
        Some(color::ACCENT)
    } else if look.image.is_some() {
        Some(color::MUTED)
    } else {
        look.word.map(|word| match word {
            Word::Keyword => color::ACCENT,
            Word::Text => color::GREEN,
            Word::Comment => color::MUTED,
            Word::Number => color::YELLOW,
        })
    };
    let background = look.mark.map(rgba);
    HighlightStyle {
        color: color.map(|color| rgb(color).into()),
        font_weight: look.bold.then_some(weight::BOLD),
        font_style: (look.italic || look.image.is_some()).then_some(FontStyle::Italic),
        background_color: background
            .or(look.code.then(|| rgb(color::RAISED)))
            .map(Into::into),
        underline: look.link.map(|_| UnderlineStyle {
            thickness: line,
            ..UnderlineStyle::default()
        }),
        strikethrough: look.strike.then(|| StrikethroughStyle {
            thickness: line,
            ..StrikethroughStyle::default()
        }),
        fade_out: None,
    }
}
