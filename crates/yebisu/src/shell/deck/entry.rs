//! The ways to the deck: a button with the number of waiting questions in
//! the sidebar's footer (the compact drawer's too) and in the rail. It is
//! there with nothing waiting as well: opening the deck is what reads the
//! hosts whose `default` session the app does not show.
use super::words;
use crate::{
    app::Smoke,
    shell::{
        sidebar::icons::Icon,
        style::{color, metric, radius, text, weight},
        text_size::TextPoints as _,
    },
};
use gpui::{AnyElement, Context, div, prelude::*, px, rgb};

/// Counts above this are drawn as `99+`.
const MOST: usize = 99;
const BADGE_HEIGHT: f32 = 16.;

fn badge(count: usize) -> String {
    if count > MOST {
        format!("{MOST}+")
    } else {
        count.to_string()
    }
}

impl Smoke {
    /// The button named `id`, `width` wide, with its QA `mark`.
    pub(in crate::shell) fn answer_deck_button(
        &self,
        id: &'static str,
        width: f32,
        mark: Option<AnyElement>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Notes that nobody read, and answers that did not go out, wait for
        // the owner as well.
        let deck = &self.shell.deck.deck;
        let unsent = self.setup.hosts.iter().map(|host| deck.unsent(host));
        let notes = deck.record().notes().len();
        let waiting = self.answer_deck_waiting() + notes + unsent.sum::<usize>();
        let ink = if waiting > 0 {
            color::YELLOW
        } else {
            color::MUTED
        };
        Icon::Questions
            .button_with_ink(id, words::count("answer-deck-open", waiting), ink)
            .relative()
            .w(px(width))
            .when(waiting > 0, |button| {
                button.child(
                    div()
                        .debug_selector(|| "answer-deck-badge".into())
                        .absolute()
                        .top(px(metric::SEGMENT_INSET))
                        .right(px(metric::SEGMENT_INSET))
                        .min_w(px(BADGE_HEIGHT))
                        .h(px(BADGE_HEIGHT))
                        .px(px(radius::BADGE))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(rgb(color::YELLOW))
                        .text_color(rgb(color::BACKGROUND))
                        .text_points(text::SMALL)
                        .font_weight(weight::BOLD)
                        .child(badge(waiting)),
                )
            })
            .children(mark)
            .on_click(cx.listener(|this, _, window, cx| this.open_answer_deck(window, cx)))
            .into_any_element()
    }
}

#[cfg(test)]
#[path = "entry_tests.rs"]
mod tests;
