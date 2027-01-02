//! The recommendation's box (docs/answer-deck-screen.md, section 2): its own
//! area, which no agent text can enter. It proposes exactly what one press
//! sends, words included, and proposes nothing that no press would send.
use super::{decision::HEADLINE, tap::Tap, words};
use crate::{
    app::Smoke,
    ask::{
        deck::{
            Content, Item, Said,
            press::{label, own_words, recommended, shown_words},
        },
        model::Risk,
    },
    qa_ax::ids,
    shell::style::{color, metric, radius, weight},
};
use gpui::{
    AnyElement, Bounds, ContentMask, Context, SharedString, TextAlign, canvas, div, fill, point,
    prelude::*, px, rgb, size as size_of,
};

/// Lines of the suggested answer where there is room for them.
const ANSWER_LINES: usize = 3;

impl Smoke {
    /// The recommendation's own box; its place stays when there is none.
    pub(super) fn deck_recommendation(
        &self,
        item: &Item,
        height: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let area = div()
            .id("answer-deck-recommendation")
            .debug_selector(|| "answer-deck-recommendation".into())
            .relative()
            .flex_none()
            .h(px(height))
            .overflow_hidden()
            .flex()
            .flex_col()
            .p(px(metric::SMALL_INSET))
            .rounded(px(radius::CARD))
            .border_1();
        let (Some(card), Some(made)) = (item.card(), item.recommendation()) else {
            // What is no question gets none, and no empty box for it.
            let question = matches!(item.content, Content::Question { .. });
            return area
                .border_color(rgb(if question {
                    color::RAISED
                } else {
                    color::SURFACE
                }))
                .text_color(rgb(color::MUTED))
                .children(question.then(|| words::text("answer-deck-recommendation-none")))
                .into_any_element();
        };
        let short = height <= HEADLINE;
        let high = card.risky() || made.risk == Risk::High;
        let risk = if card.risky() { Risk::High } else { made.risk };
        // What is proposed here is what Return sends, and nothing else is.
        let reply = recommended(card, made);
        let answer = reply.as_ref().map_or_else(
            || words::text("answer-deck-suggests-nothing"),
            |reply| words::with("answer-deck-suggests", "answer", &label(card, reply)),
        );
        // An answer in words stands in the line above already.
        let own = reply.as_ref().filter(|reply| reply.text.is_some());
        let own = own.and_then(own_words).map(|own| {
            let shown = shown_words(own);
            (shown == own, shown)
        });
        // Hidden characters in it are drawn as what they are, and then it is
        // not what would be sent.
        let as_sent = reply.as_ref().is_some_and(|reply| {
            let words = own_words(reply);
            words.is_none_or(|words| shown_words(words) == words)
        });
        let lines = if short { 1 } else { ANSWER_LINES };
        let said = as_sent.then(|| self.deck_said(Said::Suggestion, &answer, lines, cx));
        let answer = div()
            .id("answer-deck-suggestion")
            .debug_selector(|| "answer-deck-suggestion".into())
            .relative()
            .flex_1()
            .min_w_0()
            .font_weight(weight::SEMIBOLD)
            .text_color(rgb(color::ACCENT))
            .map(|line| {
                if short {
                    line.truncate()
                } else {
                    line.line_clamp(lines).text_ellipsis()
                }
            })
            .child(answer)
            .children(said);
        let risk = div()
            .flex_none()
            .text_color(rgb(if high { color::YELLOW } else { color::MUTED }))
            .child(words::with(
                "answer-deck-unverified",
                "risk",
                &words::risk(risk),
            ));
        let headline = div()
            .id("answer-deck-headline")
            .debug_selector(|| "answer-deck-headline".into())
            .flex_none()
            .font_weight(weight::SEMIBOLD)
            .line_clamp(if short || own.is_some() { 1 } else { 2 })
            .text_ellipsis()
            .child(made.headline.clone());
        area.border_color(rgb(if high { color::YELLOW } else { color::ACCENT }))
            .bg(rgb(color::BACKGROUND))
            .map(|area| {
                if short {
                    let line = div().flex().gap(px(metric::INLINE_GAP));
                    area.py(px(metric::SEGMENT_INSET))
                        .child(line.child(answer).child(risk))
                } else {
                    area.child(risk).child(div().flex().child(answer))
                }
            })
            .child(headline)
            .when(!short, |area| {
                area.children(own.map(|(as_sent, shown)| {
                    let words = format!("“{shown}”");
                    let over = as_sent.then(|| self.deck_said(Said::Words, &words, usize::MAX, cx));
                    div()
                        .id("answer-deck-drafted")
                        .debug_selector(|| "answer-deck-drafted".into())
                        .relative()
                        .flex_none()
                        .text_color(rgb(color::TEXT))
                        .child(words)
                        .children(over)
                }))
                .child(reason(made.reason.clone()))
            })
            .child(self.deck_tap(Tap::Reason, cx))
            .children(crate::qa_ax::mark(
                ids::DECK_RECOMMENDATION,
                "Recommendation",
            ))
            .into_any_element()
    }
}

/// Of `needed` lines those that `room` has whole, and whether some are cut.
fn whole_lines(needed: usize, room: f32, height: f32) -> (usize, bool) {
    let fit = (room / height).floor() as usize;
    (needed.min(fit), needed > fit)
}

/// The reason in what is left of the box, in whole lines. One that is cut
/// ends with "more": the whole box opens it in full.
fn reason(text: String) -> AnyElement {
    let text = SharedString::from(text);
    canvas(
        |_, _, _| (),
        move |bounds, (), window, cx| {
            let style = window.text_style();
            let size = style.font_size.to_pixels(window.rem_size());
            let height = window.line_height();
            let shape = |text: SharedString, ink: u32, wrap| {
                let mut run = style.to_run(text.len());
                run.color = rgb(ink).into();
                let system = window.text_system();
                system.shape_text(text, size, &[run], wrap, None)
            };
            let wrap = Some(bounds.size.width);
            let Ok(lines) = shape(text.clone(), color::MUTED, wrap) else {
                return;
            };
            let Ok(more) = shape(words::text("answer-deck-more").into(), color::ACCENT, None)
            else {
                return;
            };
            let needed = lines.iter().map(|line| line.wrap_boundaries().len() + 1);
            let room = f32::from(bounds.size.height);
            let (shown, cut) = whole_lines(needed.sum(), room, f32::from(height));
            let seen = Bounds::new(
                bounds.origin,
                size_of(bounds.size.width, height * shown as f32),
            );
            let mask = Some(ContentMask { bounds: seen });
            window.with_content_mask(mask, |window| {
                let mut at = bounds.origin;
                for line in &lines {
                    let _ = line.paint(at, height, TextAlign::Left, None, window, cx);
                    at.y += height * (line.wrap_boundaries().len() + 1) as f32;
                }
                let Some(more) = more.first().filter(|_| cut) else {
                    return;
                };
                let width = more.width() + px(metric::INLINE_GAP);
                let end = seen.bottom_right() - point(width, height);
                let under = Bounds::new(end, size_of(width, height));
                window.paint_quad(fill(under, rgb(color::BACKGROUND)));
                let at = end + point(px(metric::INLINE_GAP), px(0.));
                let _ = more.paint(at, height, TextAlign::Left, None, window, cx);
            });
        },
    )
    .flex_1()
    .min_h_0()
    .w_full()
    .into_any_element()
}

#[cfg(test)]
#[path = "suggestion_tests.rs"]
mod tests;
