//! How many agents wait, at every width: the bar above the status bar, the
//! rail's counter and the badge of the compact Menu button.
use super::{Waiting, inbox::unanswered, view};
use crate::{
    app::Smoke,
    shell::{
        design,
        rail_badges::badge_label,
        style::{color, metric, radius, text, weight},
        text_size::TextPoints as _,
    },
};
use gpui::{
    AnyElement, Context, Div, InteractiveElement as _, IntoElement as _, ParentElement as _, Role,
    Stateful, StatefulInteractiveElement as _, Styled as _, div, prelude::FluentBuilder as _, px,
    rgb,
};

/// The bar above the status bar.
const BAR_HEIGHT: f32 = 52.;
/// The line of the rail's counter.
const COUNT_LINE: f32 = 22.;
/// The badge on the Menu button.
const BADGE: f32 = 18.;

fn spoken(count: usize) -> String {
    match count {
        1 => "1 agent waiting".into(),
        count => format!("{count} agents waiting"),
    }
}

impl Smoke {
    /// How many agents wait without an answer.
    pub(crate) fn waiting_number(&mut self) -> usize {
        self.waiting_agents()
            .iter()
            .filter(|to| unanswered(to))
            .count()
    }

    /// "3 waiting": opens the list of them. Over the facts it is a badge, for
    /// it is what the eye has to catch from the other side of the screen.
    pub(super) fn waiting_count(&self, count: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let badge = design::current().question_form == design::QuestionForm::Facts;
        div()
            .id("waiting-count")
            .debug_selector(|| "waiting-count".into())
            .role(Role::Button)
            .aria_label(format!("{}. Show the list", spoken(count)))
            .flex()
            .flex_none()
            .items_center()
            .h(px(metric::TOUCH))
            .px(px(metric::INSET))
            .text_points(text::BASE)
            .font_weight(weight::BOLD)
            .map(|count| match badge {
                true => count
                    .justify_center()
                    .rounded(px(radius::CONTROL))
                    .bg(rgb(color::YELLOW))
                    .text_color(rgb(color::BACKGROUND)),
                false => count.text_color(rgb(color::YELLOW)),
            })
            .child(format!("{count} waiting"))
            .on_click(cx.listener(|this, _, window, cx| {
                cx.stop_propagation();
                this.open_waiting_list(window, cx);
            }))
    }

    /// "3 waiting · name · Next": who has waited longest, one tap away at any
    /// width.
    pub(crate) fn render_next_bar(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let design = design::current();
        let bar = match design.inbox {
            // An inbox put aside leaves the bar as the way back to it.
            design::Inbox::Main => true,
            // The dock has the count and the next question itself.
            design::Inbox::Dock => false,
            design::Inbox::None | design::Inbox::Sidebar => design.next_bar,
        };
        if !bar || self.inbox_covers_terminal() {
            return None;
        }
        let waiting: Vec<Waiting> = self.waiting_agents();
        let waiting: Vec<Waiting> = waiting.into_iter().filter(unanswered).collect();
        let elsewhere = |to: &&Waiting| !self.shows_agent(&to.line.row.identity);
        let next = waiting.iter().find(elsewhere)?.clone();
        let count = waiting.len();
        let name = next.line.shown.clone();
        let subject = view::subject(&next);
        let button = |id: &'static str, label: String| {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .role(Role::Button)
                .aria_label(label)
                .flex()
                .items_center()
                .h_full()
                .gap(px(metric::INLINE_GAP))
        };
        let list = button("waiting-count", format!("{}. Show the list", spoken(count)))
            .flex_none()
            .pl(px(metric::SIDE))
            .pr(px(metric::INSET))
            .font_weight(weight::BOLD)
            .child(format!("{count} waiting"))
            .on_click(cx.listener(|this, _, window, cx| this.open_waiting_list(window, cx)));
        let open = button("attention-next", format!("Next: {name}, {subject}"))
            .flex_1()
            .min_w_0()
            .pl(px(metric::INSET))
            .pr(px(metric::SIDE))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .line_height(px(text::AGENT_LINE))
                    .child(div().truncate().font_weight(weight::SEMIBOLD).child(name))
                    .child(div().truncate().text_points(text::SECONDARY).child(subject)),
            )
            .child(div().flex_none().font_weight(weight::BOLD).child("Next ›"))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_waiting(&next, window, cx);
            }));
        Some(
            div()
                .id("attention-bar")
                .flex()
                .flex_none()
                .items_center()
                .w_full()
                .h(px(BAR_HEIGHT))
                .bg(rgb(color::YELLOW))
                .text_color(rgb(color::BACKGROUND))
                .text_points(text::BASE)
                .child(list)
                .child(
                    div()
                        .flex_none()
                        .w(px(metric::LINE))
                        .h(px(metric::HEADING_ROW))
                        .bg(rgb(color::BACKGROUND)),
                )
                .child(open)
                .into_any_element(),
        )
    }

    /// The counter at the top of the rail, while anyone waits.
    pub(crate) fn render_rail_count(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !design::current().counts {
            return None;
        }
        let count = self.waiting_number();
        (count > 0).then(|| {
            div()
                .id("waiting-count")
                .debug_selector(|| "waiting-count".into())
                .role(Role::Button)
                .aria_label(format!("{}. Show the list", spoken(count)))
                .flex()
                .flex_none()
                .flex_col()
                .items_center()
                .justify_center()
                .w(px(
                    crate::shell::rail_badges::BUTTON_WIDTH - metric::INLINE_GAP
                ))
                .h(px(BAR_HEIGHT))
                .rounded(px(radius::CONTROL))
                .bg(rgb(color::YELLOW))
                .text_color(rgb(color::BACKGROUND))
                .font_weight(weight::BOLD)
                .child(
                    div()
                        .text_points(text::PAGE_TITLE)
                        .line_height(px(COUNT_LINE))
                        .child(badge_label(count)),
                )
                .child(
                    div()
                        .text_points(text::SMALL)
                        .line_height(px(text::AGENT_LINE))
                        .child("waiting"),
                )
                .on_click(cx.listener(|this, _, window, cx| this.open_waiting_list(window, cx)))
                .into_any_element()
        })
    }

    /// The badge on the Menu button of a compact window. The button itself
    /// opens the list, so the badge is no control of its own.
    pub(crate) fn render_menu_badge(&mut self) -> Option<Div> {
        let count = design::current().counts.then(|| self.waiting_number())?;
        (count > 0).then(|| {
            div()
                .absolute()
                .top(px(metric::SEGMENT_INSET))
                .right_0()
                .flex()
                .items_center()
                .justify_center()
                .h(px(BADGE))
                .min_w(px(BADGE))
                .px(px(metric::TIGHT_GAP - metric::LINE))
                .rounded_full()
                .bg(rgb(color::YELLOW))
                .text_color(rgb(color::BACKGROUND))
                .text_points(text::SMALL)
                .font_weight(weight::BOLD)
                .child(badge_label(count))
        })
    }
}

/// `label` with the number of waiting agents, for VoiceOver.
pub(crate) fn counted(label: &str, count: Option<usize>) -> String {
    match count.filter(|count| *count > 0) {
        Some(count) => format!("{label}, {}", spoken(count)),
        None => label.to_owned(),
    }
}
