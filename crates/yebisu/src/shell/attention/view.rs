//! One waiting agent as a card: who, what it asks, and a button for every
//! answer its terminal offers. `inbox` and `bar` place the cards.
use super::{CardOf, Phase, Waiting, buttons::dense};
use crate::{
    app::Smoke,
    core::ask::{Sent, Shown, names_a_tool},
    shell::{
        HerdrKind,
        design::{self, Card, Design, OnScreen, QuestionForm},
        herdr2_frame::sidebar::CoreRow,
        sidebar::{AgentIdentity, view::SidebarTap},
        style::{color, metric, radius, text, weight},
        text_size::{TextPoints as _, drawn},
    },
};
use gpui::{
    AnyElement, Context, DispatchPhase, HitboxBehavior, InteractiveElement as _, IntoElement as _,
    ParentElement as _, Role, StatefulInteractiveElement as _, Styled as _, TouchDragEvent,
    TouchPhase, Window, canvas, div, prelude::FluentBuilder as _, px, rgb,
};
use std::{
    hash::{DefaultHasher, Hash as _, Hasher as _},
    time::{Duration, Instant},
};

pub(in crate::shell) fn waited(since: Duration) -> String {
    match since.as_secs() {
        0..60 => "now".into(),
        s @ 60..3600 => format!("{} min", s / 60),
        s => format!("{} h", s / 3600),
    }
}

/// The part of a control's name that says whose it is.
pub(super) fn control(id: &AgentIdentity) -> String {
    format!("{}-{}", id.host, id.pane.escape_default())
}

/// The question as `room` lines; the report's words until it was read.
pub(super) fn question(to: &Waiting, room: usize) -> Shown {
    match &to.ask {
        Some(ask) if !ask.lines.is_empty() => match design::current().question_form {
            QuestionForm::Whole => ask.shown(room),
            QuestionForm::Facts => ask.without_input().shown(room),
        },
        _ => Shown {
            lines: vec![match to.report.trim() {
                "" => "Waiting for an answer".to_owned(),
                report => report.to_owned(),
            }],
            ..Shown::default()
        },
    }
}

/// What it asks, in a line.
pub(super) fn subject(to: &Waiting) -> String {
    match super::facts::of(to) {
        Some(facts) => format!("{} {}", facts.verb, facts.subject.join(" ")),
        None => question(to, 1).lines.join(" "),
    }
}

/// What the agent of an AGENTS row asks, in a line or two.
pub(crate) fn question_of(app: &Smoke, id: &AgentIdentity) -> String {
    let still = &app.shell.attention.still;
    let to = still.iter().find(|to| to.line.row.identity == *id);
    to.map(subject).unwrap_or_default()
}

/// Notes a finger on what this layer covers, before it lifts: the cards and
/// rows under it stay where they are until then.
pub(crate) fn finger_layer(cx: &mut Context<Smoke>) -> impl gpui::IntoElement {
    let entity = cx.entity().downgrade();
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, _| {
            window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture
                    && event.phase == TouchPhase::Started
                    && hitbox.is_hovered_at(event.start_position, window)
                {
                    let _ = entity.update(cx, |this, cx| {
                        this.shell.attention.finger_down(Instant::now());
                        this.wake_attention(super::state::FINGER, cx);
                    });
                }
            });
        },
    )
    .absolute()
    .inset_0()
}

impl CardOf {
    pub(super) fn id(&self) -> &AgentIdentity {
        &self.to.line.row.identity
    }

    /// Of all that changes the card's height or what its buttons do.
    pub(super) fn print(&self, expanded: bool) -> u64 {
        let mut hasher = DefaultHasher::new();
        let open = self.phase == Phase::Open;
        (open, expanded, &self.refused, &self.to.report).hash(&mut hasher);
        if let Some(ask) = &self.to.ask {
            match super::facts::of(&self.to) {
                Some(facts) => facts.hash(&mut hasher),
                None => ask.shown(0).lines.hash(&mut hasher),
            }
            for choice in &ask.choices {
                (&choice.key, &choice.label).hash(&mut hasher);
            }
        }
        hasher.finish()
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
        self.shell.attention.finger_up();
        self.shell.attention.dismiss_for(&id);
        self.close_compact_panel();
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

    /// A tap on a card opens its agent. The one line of a dock without room is
    /// too low to aim at a part of it: a tap beside its answers shows all.
    fn tap_card(&mut self, to: &Waiting, line: bool, window: &mut Window, cx: &mut Context<Self>) {
        let read = to.ask.as_ref();
        if line && read.is_some_and(|ask| !ask.choices.is_empty()) {
            self.shell.attention.finger_up();
            window.dismiss_virtual_keyboard();
            cx.notify();
        } else {
            self.open_waiting(to, window, cx);
        }
    }

    /// Cards below each other in `width` points, noting where each stands.
    pub(super) fn draw_cards(
        &mut self,
        cards: &[CardOf],
        width: f32,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        self.draw_cards_as(&design::current(), cards, width, cx)
    }

    /// The same in another form than the design's own.
    pub(super) fn draw_cards_as(
        &mut self,
        design: &Design,
        cards: &[CardOf],
        width: f32,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let now = Instant::now();
        let attention = &mut self.shell.attention;
        let placed = cards.iter().map(|card| {
            let expanded = attention.expanded.contains(card.id());
            (card.id().clone(), card.print(expanded))
        });
        let placed = placed.collect();
        let guard = Duration::from_millis(design.guard_ms);
        if attention.draws(placed, now) && !guard.is_zero() {
            self.wake_attention(guard, cx);
        }
        cards
            .iter()
            .map(|card| self.card(card, design, width, cx))
            .collect()
    }

    fn card(
        &self,
        card: &CardOf,
        design: &Design,
        width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (id, to) = (card.id(), &card.to);
        let shown_now = self.shows_agent(id);
        let expanded = self.shell.attention.expanded.contains(id);
        let slim = shown_now && design.on_screen == OnScreen::Slim && !expanded;
        let form = if expanded { Card::Full } else { design.card };
        let place = to.line.place(&self.setup.host_name(&id.host));
        let room = width - 2. * (metric::INSET + metric::LINE);
        let spoken = question(to, 0).lines.join(" ");
        let open = to.clone();
        let name = format!("attention-card-{}", control(id));
        let selector = name.clone();
        // The dock itself flashes: it is one place for every question.
        let docked = design.inbox == design::Inbox::Dock && !self.inbox_covers_terminal();
        let line_of_dock = docked && design.card != design::current().card;
        let flash = self.shell.attention.flash(Some(id)).filter(|_| !docked);
        let frame = div()
            .id(gpui::ElementId::Name(name.into()))
            .debug_selector(move || selector.clone())
            .role(Role::Group)
            .aria_label(to.line.shown.clone())
            .flex()
            .flex_none()
            .flex_col()
            .w(px(width))
            .px(px(metric::INSET))
            .gap(px(metric::TIGHT_GAP))
            .rounded(px(radius::CARD))
            .border_1()
            .border_color(rgb(if shown_now {
                color::ACCENT
            } else {
                color::RAISED
            }))
            .bg(rgb(color::RAISED))
            .relative()
            .children(flash.map(|light| light.rounded(px(radius::CARD))))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.tap_card(&open, line_of_dock, window, cx);
            }));
        // VoiceOver reads this part as one button beside the answers; a finger
        // may land anywhere on the card.
        let open = to.clone();
        let words = div()
            .id("attention-words")
            .role(Role::Button)
            .aria_label(format!(
                "Open {}, {place}, waiting {}: {spoken}",
                to.line.shown,
                waited(to.since)
            ))
            .flex()
            .flex_col()
            .gap(px(metric::TIGHT_GAP))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.tap_card(&open, line_of_dock, window, cx);
            }));
        let place_line = |words: String| {
            div()
                .min_w_0()
                .truncate()
                .text_points(text::SECONDARY)
                .text_color(rgb(color::MUTED))
                .child(words)
        };
        // An answered card says how far its answer got.
        let (age, ink) = match (&card.phase, &to.sent) {
            (Phase::Answered(_), Some(Sent::Sending)) => ("Sending…".into(), color::MUTED),
            (Phase::Answered(_), _) => ("Sent".into(), color::GREEN),
            _ => (waited(to.since), color::MUTED),
        };
        let age = div()
            .flex_none()
            .text_points(text::SECONDARY)
            .text_color(rgb(ink))
            .child(age);
        let head = |rest: Option<String>| {
            div()
                .flex()
                .items_baseline()
                .gap(px(metric::INLINE_GAP))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_points(text::NAME)
                        .font_weight(weight::BOLD)
                        .child(to.line.shown.clone()),
                )
                .child(div().flex_1().min_w_0().children(rest.map(place_line)))
                .child(age)
        };
        let refused = card.refused.clone().map(|why| {
            div()
                .text_points(text::SECONDARY)
                .text_color(rgb(color::RED))
                .child(why)
        });
        if slim {
            return frame
                .justify_center()
                .h(px(metric::TOUCH))
                .overflow_hidden()
                .child(words.child(head(Some(format!("on screen · {place}")))))
                .into_any_element();
        }
        let line = |words: String| {
            div()
                .w_full()
                .text_points(design.question_size)
                .child(words)
        };
        // The subject stands out: it is what most answers depend on.
        let lines = |words: Vec<String>| {
            let title = words.first().is_some_and(|line| names_a_tool(line));
            let words = words.into_iter().enumerate().map(|(index, words)| {
                line(words)
                    .when(index == usize::from(title), |line| {
                        line.font_weight(weight::MEDIUM)
                    })
                    .when(index == 0 && title, |line| {
                        line.text_color(rgb(color::MUTED))
                    })
            });
            div().flex().flex_col().w_full().children(words)
        };
        let facts = super::facts::of(to).filter(|_| form == Card::Full);
        if let Some(form) =
            facts.and_then(|facts| super::facts::Form::of(facts, design, room, expanded))
        {
            let more = self.more(card, &form.shown(), cx);
            // The name comes first where both have no room.
            let wide = room >= super::verbs::WIDE;
            let (beside, below) = match wide {
                true => (Some(place), None),
                false => (None, Some(place_line(place))),
            };
            return frame
                .py(px(metric::ROW_GAP))
                .child(
                    words
                        .child(head(beside))
                        .children(below)
                        .child(form.draw(design)),
                )
                .children(more.map(|more| div().flex().justify_end().child(more)))
                .children(refused)
                .children(self.answers(card, design, room, cx))
                .into_any_element();
        }
        match form {
            Card::Full => {
                let room_for = if expanded { 0 } else { design.question_lines };
                let shown = question(to, room_for);
                let more = self.more(card, &shown, cx);
                frame
                    .py(px(metric::ROW_GAP))
                    .child(words.child(head(None)).child(lines(shown.lines)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(metric::INLINE_GAP))
                            .child(place_line(place))
                            .children(more),
                    )
                    .children(refused)
                    .children(self.answers(card, design, room, cx))
                    .into_any_element()
            }
            Card::TwoLines => {
                let (subject, _) = dense(to, design.question_size, room);
                let mark = super::facts::marked(to).map(|mark| div().flex().child(mark));
                frame
                    .py(px(metric::INLINE_GAP))
                    .child(
                        words.child(head(Some(place))).children(mark).child(
                            line(subject)
                                .font_weight(weight::MEDIUM)
                                .line_clamp(2)
                                .text_ellipsis(),
                        ),
                    )
                    .children(refused)
                    .children(self.answers(card, design, room, cx))
                    .into_any_element()
            }
            Card::OneLine => {
                let (beside, answers) = self.inline_answers(card, design, room, cx);
                let (subject, _) = dense(to, super::facts::small(design), beside);
                let below = card.refused.clone().unwrap_or(subject);
                let words = words
                    .flex_1()
                    .min_w_0()
                    .gap_0()
                    .line_height(px(text::AGENT_LINE))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(metric::TIGHT_GAP))
                            .children(super::facts::marked(to))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(weight::BOLD)
                                    .child(to.line.shown.clone()),
                            ),
                    )
                    .child(
                        div()
                            .line_clamp(2)
                            .text_ellipsis()
                            .text_size(drawn(super::facts::small(design)))
                            .text_color(rgb(match card.refused {
                                Some(_) => color::RED,
                                None => color::MUTED,
                            }))
                            .child(below),
                    );
                frame
                    .px(px(metric::INLINE_GAP))
                    .py(px(metric::SEGMENT_INSET))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(metric::TIGHT_GAP))
                            .min_h(px(metric::TOUCH))
                            .child(words)
                            .children(answers),
                    )
                    .into_any_element()
            }
        }
    }
}
