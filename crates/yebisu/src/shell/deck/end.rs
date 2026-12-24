//! After the last card: what was done, what was not, and what the deck
//! cannot see. It never says that nothing waits while some host was not
//! read. It stays until it is closed or the owner asks for new questions.
use super::{
    links::Reach,
    tap::Tap,
    view::{Frame, Look, button},
    words,
};
use crate::{
    app::Smoke,
    qa_ax::ids,
    shell::{
        style::{color, metric, text, weight},
        text_size::TextPoints as _,
    },
};
use gpui::{AnyElement, Context, div, prelude::*, px, rgb};

/// Lines of what was decided without this device; the rest is counted.
const ELSEWHERE: usize = 12;

impl Smoke {
    pub(super) fn deck_end(&self, _: Frame, cx: &mut Context<Self>) -> AnyElement {
        let deck = &self.shell.deck.deck;
        let tally = deck.record().tally;
        let unread = self.deck_unread();
        let waiting = deck.waiting();
        let title = if waiting > 0 {
            words::count("answer-deck-new", waiting)
        } else if tally.answered > 0 {
            words::text("answer-deck-done")
        } else if unread.is_empty() {
            words::text("answer-deck-empty")
        } else {
            words::text("answer-deck-empty-read")
        };
        let time = self.shell.deck.visit.as_ref().and_then(|visit| {
            let last = visit.last_answer?;
            Some(crate::i18n::text_with(
                "answer-deck-done-in",
                &[
                    ("count", tally.answered.into()),
                    ("time", words::clock(last - visit.opened).into()),
                ],
            ))
        });
        let counts = [
            (tally.delivered, "answer-deck-delivered"),
            (tally.elsewhere, "answer-deck-elsewhere"),
            (tally.problems, "answer-deck-problems"),
        ];
        let counts = counts
            .into_iter()
            .filter(|(count, _)| *count > 0)
            .map(|(count, id)| words::count(id, count));
        let elsewhere = deck.record().elsewhere();
        let more = elsewhere.len().saturating_sub(ELSEWHERE);
        div()
            .id("answer-deck-end")
            .debug_selector(|| "answer-deck-end".into())
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(metric::GAP))
            .p(px(metric::SIDE))
            .pt(px(metric::TOUCH))
            .child(
                div()
                    .text_points(text::PAGE_TITLE)
                    .font_weight(weight::SEMIBOLD)
                    .child(title),
            )
            .children(time)
            .children(counts)
            .when(waiting > 0, |end| {
                end.child(
                    button(
                        "answer-deck-show-new",
                        words::text("answer-deck-show-new"),
                        Look::Main,
                    )
                    .child(self.deck_tap(Tap::Next, cx))
                    .children(crate::qa_ax::mark(ids::DECK_SHOW_NEW, "Show new")),
                )
            })
            .children(unread.into_iter().map(|line| {
                div()
                    .id("answer-deck-unread")
                    .debug_selector(|| "answer-deck-unread".into())
                    .text_color(rgb(color::YELLOW))
                    .child(line)
            }))
            .when(!elsewhere.is_empty(), |end| {
                end.child(
                    div()
                        .font_weight(weight::SEMIBOLD)
                        .text_color(rgb(color::MUTED))
                        .child(words::text("answer-deck-elsewhere-title")),
                )
                .children(elsewhere.iter().rev().take(ELSEWHERE).map(|decided| {
                    let host = self.setup.host_name(&decided.host).display().to_owned();
                    div()
                        .max_w_full()
                        .truncate()
                        .text_color(rgb(color::MUTED))
                        .child(words::elsewhere(decided, &host))
                }))
                .children((more > 0).then(|| words::count("answer-deck-elsewhere-more", more)))
            })
            .into_any_element()
    }

    /// What the deck cannot see, a line for each host.
    fn deck_unread(&self) -> Vec<String> {
        let hosts = self.setup.hosts.iter().filter_map(|host| {
            let connected = self
                .terminal_for(host, crate::shell::HerdrKind::Herdr2)
                .is_some_and(|view| view.live.connected);
            let id = match self.shell.deck.links.reach(host, connected) {
                Reach::Read => return None,
                Reach::Loading => "answer-deck-loading",
                Reach::NoSession => "answer-deck-host-none",
                Reach::Offline => "answer-deck-host-offline",
            };
            let name = self.setup.host_name(host).display().to_owned();
            Some(words::with(id, "host", &name))
        });
        hosts.collect()
    }
}
