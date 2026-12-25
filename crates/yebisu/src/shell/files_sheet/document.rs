//! A Markdown document's blocks. A link shows its address before it opens,
//! and nothing a document names is ever fetched.
use super::{
    Page,
    lines::{LINE, coloured},
};
use crate::{
    app::Smoke,
    host_files::{
        lexer::Colours,
        markdown::{Block, Document, Inline, Kind},
    },
    shell::{
        style::{color, metric, radius, text, weight},
        text_size::TextPoints as _,
    },
};
use gpui::{
    AnyElement, Context, FontStyle, HighlightStyle, InteractiveText, Role, StrikethroughStyle,
    StyledText, UnderlineStyle, WeakEntity, div, list, prelude::*, px, relative, rgb,
};
use std::sync::Arc;

/// The narrowest a table's column gets; a wider table scrolls sideways.
const COLUMN: f32 = 88.;
const QUOTE_BAR: f32 = 3.;

pub(super) fn formatted(
    page: &Page,
    document: &Arc<Document>,
    family: &str,
    cx: &mut Context<Smoke>,
) -> AnyElement {
    let (document, family) = (document.clone(), family.to_owned());
    list(
        page.blocks.clone(),
        cx.processor(move |_, index: usize, _, cx| {
            let view = cx.entity().downgrade();
            match document.blocks.get(index) {
                Some(block) => drawn_block(index, block, &family, &view),
                None => div().into_any_element(),
            }
        }),
    )
    .size_full()
    .into_any_element()
}

fn drawn_block(index: usize, block: &Block, family: &str, view: &WeakEntity<Smoke>) -> AnyElement {
    let words = |part: usize, text: &Inline| inline((index, part), text, family, view);
    let body = match &block.kind {
        Kind::Heading { level, text: title } => {
            let size = match level {
                1 => text::PAGE_TITLE,
                2 => text::SHEET_TITLE,
                _ => text::NAME,
            };
            div()
                .id(("files-heading", index))
                .debug_selector(move || format!("files-heading-{index}"))
                .role(Role::Heading)
                .aria_label(title.text.clone())
                .pt(px(metric::INLINE_GAP))
                .text_points(size)
                .font_weight(weight::BOLD)
                .child(words(0, title))
                .into_any_element()
        }
        Kind::Paragraph(paragraph) => words(0, paragraph),
        Kind::Item {
            depth,
            marker,
            text,
        } => div()
            .flex()
            .gap(px(metric::INLINE_GAP))
            .pl(px(metric::SIDE * *depth as f32))
            .child(
                div()
                    .flex_none()
                    .text_color(rgb(color::MUTED))
                    .child(marker.clone()),
            )
            .child(div().flex_1().min_w_0().child(words(0, text)))
            .into_any_element(),
        Kind::Code {
            language,
            lines,
            colours,
        } => code(index, language, (lines, colours), family),
        Kind::Table { head, rows } => table(index, head, rows, &words),
        Kind::Rule => div()
            .h(px(metric::LINE))
            .my(px(metric::TIGHT_GAP))
            .bg(rgb(color::SEPARATOR))
            .into_any_element(),
    };
    let tight = matches!(block.kind, Kind::Item { .. });
    let mut quoted = div()
        .w_full()
        .px(px(metric::SIDE))
        .py(px(if tight {
            metric::TIGHT_GAP / 2.
        } else {
            metric::TIGHT_GAP
        }))
        .flex()
        .gap(px(metric::INLINE_GAP))
        .text_points(text::NAME)
        .line_height(relative(LINE));
    for _ in 0..block.quote {
        quoted = quoted.child(div().flex_none().w(px(QUOTE_BAR)).bg(rgb(color::SLATE)));
    }
    quoted
        .child(div().flex_1().min_w_0().child(body))
        .into_any_element()
}

/// Text with its looks; its links ask first (`Smoke::files_link`).
fn inline(
    (block, part): (usize, usize),
    text: &Inline,
    family: &str,
    view: &WeakEntity<Smoke>,
) -> AnyElement {
    let looks = text.spans.iter().map(|span| {
        let style = span.style;
        let look = HighlightStyle {
            color: span.link.map(|_| rgb(color::ACCENT).into()),
            font_weight: style.bold.then_some(weight::BOLD),
            font_style: style.italic.then_some(FontStyle::Italic),
            background_color: style.code.then(|| rgb(color::RAISED).into()),
            underline: span.link.map(|_| UnderlineStyle {
                thickness: px(metric::LINE),
                ..UnderlineStyle::default()
            }),
            strikethrough: style.strike.then(|| StrikethroughStyle {
                thickness: px(metric::LINE),
                ..StrikethroughStyle::default()
            }),
            fade_out: None,
        };
        (span.range.clone(), look)
    });
    let code = text
        .spans
        .iter()
        .filter(|span| span.style.code)
        .map(|span| (span.range.clone(), family.to_owned().into()));
    let styled = StyledText::new(text.text.clone())
        .with_highlights(looks)
        .with_font_family_overrides(code);
    let (ranges, links): (Vec<_>, Vec<_>) = text
        .spans
        .iter()
        .filter_map(|span| Some((span.range.clone(), text.links.get(span.link?)?.clone())))
        .unzip();
    if links.is_empty() {
        return styled.into_any_element();
    }
    let view = view.clone();
    let id = gpui::ElementId::Name(format!("files-text-{block}-{part}").into());
    InteractiveText::new(id, styled)
        .on_click(ranges, move |index, _, app| {
            if let Some(url) = links.get(index) {
                let _ = view.update(app, |this, cx| this.files_link(url, cx));
            }
        })
        .into_any_element()
}

fn code(
    index: usize,
    language: &str,
    (lines, colours): (&[String], &[Colours]),
    family: &str,
) -> AnyElement {
    let mermaid = language.eq_ignore_ascii_case("mermaid");
    div()
        .rounded(radius::of(radius::CONTROL))
        .bg(rgb(color::BACKGROUND))
        .children(mermaid.then(|| {
            div()
                .px(px(metric::INSET))
                .pt(px(metric::INLINE_GAP))
                .text_points(text::SMALL)
                .text_color(rgb(color::MUTED))
                .child("Mermaid diagram, shown as its source")
        }))
        .child(
            div()
                .id(("files-code", index))
                .overflow_x_scroll()
                .p(px(metric::INSET))
                .text_points(text::BASE)
                .font_family(family.to_owned())
                .whitespace_nowrap()
                .children(lines.iter().zip(colours).map(|(line, colours)| {
                    // An empty line keeps its height.
                    let shown = if line.is_empty() { " " } else { line };
                    div().child(coloured(shown, colours))
                })),
        )
        .into_any_element()
}

fn table(
    index: usize,
    head: &[Inline],
    rows: &[Vec<Inline>],
    words: &dyn Fn(usize, &Inline) -> AnyElement,
) -> AnyElement {
    let row = |number: usize, cells: &[Inline]| {
        div()
            .flex()
            .border_b_1()
            .border_color(rgb(color::SEPARATOR))
            .children(cells.iter().enumerate().map(|(column, cell)| {
                div()
                    .flex_1()
                    .min_w(px(COLUMN))
                    .p(px(metric::TIGHT_GAP))
                    .child(words(number * head.len() + column, cell))
            }))
    };
    div()
        .id(("files-table", index))
        .overflow_x_scroll()
        .text_points(text::BASE)
        .child(row(0, head).font_weight(weight::SEMIBOLD))
        .children(
            rows.iter()
                .enumerate()
                .map(|(at, cells)| row(at + 1, cells)),
        )
        .into_any_element()
}
