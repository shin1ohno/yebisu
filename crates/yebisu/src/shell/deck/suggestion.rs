//! The recommendation's box (docs/answer-deck-screen.md, section 2): its own
//! area, which no agent text can enter. It proposes exactly what one press
//! sends, words included, and proposes nothing that no press would send.
use super::{decision::HEADLINE, tap::Tap, words};
use crate::{
    app::Smoke,
    ask::{
        deck::{
            Content, Item,
            press::{label, own_words, recommended},
        },
        model::Risk,
    },
    qa_ax::ids,
    shell::style::{color, metric, radius, weight},
};
use gpui::{AnyElement, Context, canvas, div, prelude::*, px, rgb};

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
            let empty = matches!(item.content, Content::Question { .. })
                .then(|| words::text("answer-deck-recommendation-none"));
            return area
                .border_color(rgb(color::RAISED))
                .text_color(rgb(color::MUTED))
                .children(empty)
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
        let own = reply.as_ref().and_then(own_words).map(|own| {
            let shown = crate::ask::text::clean(own, crate::ask::text::Kind::Prose).text;
            (shown == own, shown)
        });
        let answer = div()
            .flex_1()
            .min_w_0()
            .truncate()
            .font_weight(weight::SEMIBOLD)
            .text_color(rgb(color::ACCENT))
            .child(answer);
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
                    div()
                        .id("answer-deck-drafted")
                        .debug_selector(|| "answer-deck-drafted".into())
                        .relative()
                        .flex_none()
                        .text_color(rgb(color::TEXT))
                        .child(format!("“{shown}”"))
                        .child(self.watch_deck_words(as_sent, cx))
                }))
                .child(
                    div()
                        .line_clamp(3)
                        .text_ellipsis()
                        .text_color(rgb(color::MUTED))
                        .child(made.reason.clone()),
                )
            })
            .child(self.deck_tap(Tap::Reason, cx))
            .children(crate::qa_ax::mark(
                ids::DECK_RECOMMENDATION,
                "Recommendation",
            ))
            .into_any_element()
    }

    /// Tells the deck whether the suggestion's own words were painted in
    /// full: only then does one press send them. `as_sent` when they are
    /// drawn as they are.
    fn watch_deck_words(&self, as_sent: bool, cx: &mut Context<Self>) -> AnyElement {
        let entity = cx.entity();
        canvas(
            |_, _, _| (),
            move |bounds, (), window, cx| {
                let seen = window.content_mask().bounds.intersect(&bounds);
                let slack = px(1.);
                let full = as_sent
                    && seen.size.height >= bounds.size.height - slack
                    && seen.size.width >= bounds.size.width - slack;
                entity.update(cx, |this, cx| {
                    if this.shell.deck.deck.words_painted(full) {
                        cx.defer_in(window, |_, _, cx| cx.notify());
                    }
                });
            },
        )
        .absolute()
        .inset_0()
        .into_any_element()
    }
}
