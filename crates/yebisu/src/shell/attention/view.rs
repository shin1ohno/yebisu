//! Cards of the waiting agents, in the sidebar or over the terminal column,
//! and the bar that says how many wait.
use super::Waiting;
use crate::{
    app::Smoke,
    core::ask::{Choice, Sent},
    shell::{
        HerdrKind,
        design::{self, Inbox},
        herdr2_frame::sidebar::CoreRow,
        sidebar::view::SidebarTap,
        style::{color, metric, radius, text, tint, weight},
        text_size::TextPoints as _,
    },
};
use gpui::{
    AnyElement, Context, Hsla, InteractiveElement as _, IntoElement as _, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, Window, div, prelude::FluentBuilder as _, px,
    rgb,
};
use std::time::{Duration, Instant};

/// The bar above the status bar.
const BAR_HEIGHT: f32 = 52.;
/// The widest card over the terminal column.
const CARD_WIDTH: f32 = 720.;

pub(in crate::shell) fn waited(since: Duration) -> String {
    match since.as_secs() {
        0..60 => "now".into(),
        s @ 60..3600 => format!("{} min", s / 60),
        s => format!("{} h", s / 3600),
    }
}

impl Smoke {
    /// Opens a waiting agent's terminal, as its AGENTS row does.
    pub(crate) fn open_waiting(
        &mut self,
        to: &Waiting,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = to.line.row.identity.clone();
        self.shell.attention.dismiss();
        match id.kind {
            HerdrKind::Herdr1 => {
                let tap = SidebarTap::Agent {
                    host: id.host,
                    pane: id.pane,
                    boot: to.boot.clone(),
                    generation: to.generation,
                };
                self.tap_row(tap, window, cx);
            }
            HerdrKind::Herdr2 => {
                window.dismiss_virtual_keyboard();
                let target = CoreRow::Agent(id.pane);
                if let Err(error) =
                    self.open_herdr2_row(&id.host, &to.boot, to.generation, target, cx)
                {
                    self.terminal.live.status = error.to_string();
                }
            }
        }
        cx.notify();
    }

    /// The cards at the top of the sidebar list.
    pub(crate) fn render_waiting_cards(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if design::current().inbox != Inbox::Sidebar {
            return None;
        }
        self.cards(false, cx)
    }

    /// The cards over the terminal column, while agents wait and the user has
    /// not put them aside.
    pub(crate) fn render_waiting_inbox(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if design::current().inbox != Inbox::Main || self.shell.attention.is_dismissed() {
            return None;
        }
        let cards = self.cards(true, cx)?;
        let close = div()
            .id("attention-close")
            .debug_selector(|| "attention-close".into())
            .role(Role::Button)
            .h(px(metric::TOUCH))
            .px(px(metric::INSET))
            .flex()
            .items_center()
            .text_points(text::NAME)
            .text_color(rgb(color::ACCENT))
            .child("Show terminal")
            .on_click(cx.listener(|this, _, _, cx| {
                this.shell.attention.dismiss();
                cx.notify();
            }));
        Some(
            div()
                .id("attention-inbox")
                .debug_selector(|| "attention-inbox".into())
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .flex_col()
                .items_center()
                .bg(rgb(color::BACKGROUND))
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .w_full()
                        .max_w(px(CARD_WIDTH))
                        .justify_end()
                        .child(close),
                )
                .child(
                    div()
                        .id("attention-inbox-list")
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .flex()
                        .flex_col()
                        .items_center()
                        .overflow_y_scroll()
                        .child(div().w_full().max_w(px(CARD_WIDTH)).child(cards)),
                )
                .into_any_element(),
        )
    }

    fn cards(&mut self, wide: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let waiting = self.waiting_agents();
        let shown: Vec<Waiting> = waiting
            .into_iter()
            .filter(|to| to.sent != Some(Sent::Delivered))
            .collect();
        let ids = shown
            .iter()
            .map(|to| to.line.row.identity.clone())
            .collect();
        self.shell.attention.draws(ids, Instant::now());
        if shown.is_empty() {
            return None;
        }
        let heading = div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(metric::HEADING_ROW))
            .px(px(metric::SIDE))
            .text_points(text::SMALL)
            .font_weight(weight::SEMIBOLD)
            .text_color(rgb(color::YELLOW))
            .debug_selector(|| "attention-heading".into())
            .child(format!("WAITING FOR YOU · {}", shown.len()));
        let cards: Vec<_> = shown.iter().map(|to| self.card(to, wide, cx)).collect();
        Some(
            div()
                .flex()
                .flex_col()
                .w_full()
                .gap(px(metric::INLINE_GAP))
                .pb(px(metric::GAP))
                .child(heading)
                .children(cards)
                .into_any_element(),
        )
    }

    fn card(&self, to: &Waiting, wide: bool, cx: &mut Context<Self>) -> AnyElement {
        let design = design::current();
        let id = &to.line.row.identity;
        let key = format!("{}-{}", id.host, id.pane.escape_default());
        let place = to.line.place(&self.setup.host_name(&id.host));
        let question = question_text(to, design.question_lines);
        let open = to.clone();
        let card_id = format!("attention-card-{key}");
        let name_id = card_id.clone();
        let refused = match &to.sent {
            Some(Sent::Refused(why)) => Some(why.clone()),
            _ => None,
        };
        div()
            .id(gpui::ElementId::Name(card_id.into()))
            .debug_selector(move || name_id.clone())
            .role(Role::Button)
            .aria_label(format!("{} waits: {}", to.line.shown, question.join(" ")))
            .flex()
            .flex_none()
            .flex_col()
            .mx(px(metric::INLINE_GAP))
            .p(px(metric::INSET))
            .gap(px(metric::TIGHT_GAP))
            .rounded(px(radius::CARD))
            .bg(rgb(color::RAISED))
            .when(self.shows_agent(id), |card| {
                card.border_1().border_color(rgb(color::ACCENT))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(metric::INLINE_GAP))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_points(text::NAME)
                            .font_weight(weight::BOLD)
                            .child(to.line.shown.clone()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_points(text::SECONDARY)
                            .text_color(rgb(color::MUTED))
                            .child(waited(to.since)),
                    ),
            )
            .children(question.into_iter().map(|line| {
                div()
                    .w_full()
                    .text_points(design.question_size)
                    .text_color(rgb(color::TEXT))
                    .when(!wide, |line| line.line_clamp(2))
                    .child(line)
            }))
            .child(
                div()
                    .truncate()
                    .text_points(text::SECONDARY)
                    .text_color(rgb(color::MUTED))
                    .child(place),
            )
            .children(refused.map(|why| {
                div()
                    .text_points(text::SECONDARY)
                    .text_color(rgb(color::RED))
                    .child(why)
            }))
            .when(design.answer_on_card, |card| {
                card.children(self.answers(to, &key, wide, cx))
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_waiting(&open, window, cx);
            }))
            .into_any_element()
    }

    fn answers(
        &self,
        to: &Waiting,
        key: &str,
        wide: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let choices = &to.ask.as_ref()?.choices;
        if choices.is_empty() {
            return None;
        }
        let design = design::current();
        let sending = to.sent == Some(Sent::Sending);
        let stacked = design.stacked_buttons || wide;
        let button = |choice: &Choice| {
            let id = format!("attention-answer-{key}-{}", choice.key);
            let name = id.clone();
            let (to, pressed) = (to.clone(), choice.key.clone());
            div()
                .id(gpui::ElementId::Name(id.into()))
                .debug_selector(move || name.clone())
                .role(Role::Button)
                .aria_label(format!("Answer {}: {}", to.line.shown, choice.label))
                .flex()
                .items_center()
                .min_w_0()
                .h(px(design.button_height))
                .px(px(metric::SMALL_INSET))
                .when(!stacked, |b| b.flex_1().justify_center())
                .rounded(px(radius::CONTROL))
                .bg(Hsla::from(tint::SELECTED))
                .text_points(text::BASE)
                .font_weight(weight::MEDIUM)
                .text_color(rgb(if sending {
                    color::DISABLED
                } else {
                    color::TEXT
                }))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .child(format!("{} {}", choice.key, choice.label)),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if let Err(error) = this.answer_waiting(&to, &pressed) {
                        this.terminal.live.status = error.to_string();
                    }
                    cx.notify();
                }))
        };
        let row = div().flex().w_full().gap(px(metric::TIGHT_GAP));
        let row = if stacked { row.flex_col() } else { row };
        Some(row.children(choices.iter().map(button)).into_any_element())
    }

    /// "3 waiting · Next": who has waited longest, one tap away at any width.
    pub(crate) fn render_next_bar(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !design::current().next_bar {
            return None;
        }
        let waiting = self.waiting_agents();
        let next = waiting
            .iter()
            .find(|to| !self.shows_agent(&to.line.row.identity) && to.sent.is_none())?
            .clone();
        let name = next.line.shown.clone();
        let count = waiting.len();
        Some(
            div()
                .id("attention-next")
                .debug_selector(|| "attention-next".into())
                .role(Role::Button)
                .aria_label(format!("{count} waiting. Next: {name}"))
                .flex()
                .flex_none()
                .items_center()
                .gap(px(metric::GAP))
                .h(px(BAR_HEIGHT))
                .px(px(metric::SIDE))
                .bg(rgb(color::YELLOW))
                .text_color(rgb(color::BACKGROUND))
                .text_points(text::NAME)
                .child(
                    div()
                        .flex_none()
                        .font_weight(weight::BOLD)
                        .child(format!("{count} waiting")),
                )
                .child(div().flex_1().min_w_0().truncate().child(name))
                .child(div().flex_none().font_weight(weight::BOLD).child("Next ›"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.shell.attention.reopen();
                    this.open_waiting(&next, window, cx);
                }))
                .into_any_element(),
        )
    }
}

/// The last lines of the question; the report's words until it is read.
fn question_text(to: &Waiting, lines: usize) -> Vec<String> {
    match &to.ask {
        Some(ask) if !ask.lines.is_empty() => {
            ask.lines[ask.lines.len().saturating_sub(lines)..].to_vec()
        }
        _ => vec![to.report.clone()],
    }
}
