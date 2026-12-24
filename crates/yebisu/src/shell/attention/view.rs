//! One waiting agent as a card: who, what it asks, and a button for every
//! answer its terminal offers. `inbox` and `bar` place the cards.
use super::{CardOf, Phase, Waiting, label};
use crate::{
    app::Smoke,
    core::ask::{Choice, Shown, names_a_tool},
    shell::{
        HerdrKind,
        design::{self, Card, Design, Labels, OnScreen},
        herdr2_frame::sidebar::CoreRow,
        sidebar::{AgentIdentity, view::SidebarTap},
        style::{color, metric, radius, text, tint, weight},
        text_size::{TextPoints as _, drawn},
    },
};
use gpui::{
    AnyElement, Context, DispatchPhase, Div, HitboxBehavior, Hsla, InteractiveElement as _,
    IntoElement as _, ParentElement as _, Role, Stateful, StatefulInteractiveElement as _,
    Styled as _, TouchDragEvent, TouchPhase, Window, canvas, div, prelude::FluentBuilder as _, px,
    rgb,
};
use std::{
    hash::{DefaultHasher, Hash as _, Hasher as _},
    time::{Duration, Instant},
};

/// The most rows of text on a button beside others; longer words go below
/// each other.
const BUTTON_ROWS: usize = 3;
/// The least room a one-line card leaves its name and subject.
const WORDS: f32 = 96.;
/// The least width of a button beside others.
pub(super) const BUTTON: f32 = 56.;
/// The key and its gap before a button's words.
const KEY: f32 = 14.;

pub(super) fn waited(since: Duration) -> String {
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
        Some(ask) if !ask.lines.is_empty() => ask.shown(room),
        _ => Shown {
            lines: vec![to.report.clone()],
            ..Shown::default()
        },
    }
}

/// What the agent of an AGENTS row asks, in a line or two.
pub(crate) fn question_of(app: &Smoke, id: &AgentIdentity) -> String {
    let still = &app.shell.attention.still;
    let to = still.iter().find(|to| to.line.row.identity == *id);
    to.map(|to| question(to, 1).lines.join(" "))
        .unwrap_or_default()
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
            ask.shown(0).lines.hash(&mut hasher);
            for choice in &ask.choices {
                (&choice.key, &choice.label).hash(&mut hasher);
            }
        }
        hasher.finish()
    }
}

/// The buttons a one-line card has room for.
#[derive(Clone, Copy, PartialEq)]
enum Inline {
    All,
    /// Yes and no; the rest on demand.
    Ends,
    None,
}

/// Which buttons fit, and the points they leave for the words.
fn inline(choices: &[Choice], labels: &[String], room: f32) -> (Inline, f32) {
    let needed = |index: usize| {
        let around = 2. * (metric::INLINE_GAP + metric::LINE);
        let words = label::width(&labels[index], text::BASE) + around;
        words.max(metric::TOUCH) + metric::TIGHT_GAP
    };
    let room = room - WORDS;
    let all = (0..labels.len()).map(needed).sum::<f32>();
    let ends = needed(0) + needed(labels.len() - 1) + metric::TOUCH + metric::TIGHT_GAP;
    if all <= room {
        (Inline::All, room + WORDS - all)
    } else if label::yes_to_no(choices) && ends <= room {
        (Inline::Ends, room + WORDS - ends)
    } else {
        (Inline::None, 0.)
    }
}

/// The question in the two rows a dense card has for it, and whether part of
/// it is missing there.
fn dense(to: &Waiting, size: f32, room: f32) -> (String, bool) {
    let shown = question(to, 0);
    let title = shown.lines.len() > 1 && names_a_tool(&shown.lines[0]);
    let lines = &shown.lines[usize::from(title)..];
    let fits = |words: &String| label::lines(words, size, room) <= 2;
    let all = lines.join(" · ");
    if fits(&all) {
        return (all, shown.is_cut());
    }
    let fewer = (1..lines.len())
        .rev()
        .map(|count| lines[..count].join(" · "));
    let most = fewer.into_iter().find(fits);
    (most.unwrap_or_else(|| lines[0].clone()), true)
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

    /// Cards below each other in `width` points, noting where each stands.
    pub(super) fn cards(
        &mut self,
        cards: &[CardOf],
        width: f32,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let design = design::current();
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
            .map(|card| self.card(card, &design, width, cx))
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
        let room = width - 2. * metric::INSET;
        let spoken = question(to, 0).lines.join(" ");
        let open = to.clone();
        let name = format!("attention-card-{}", control(id));
        let selector = name.clone();
        let frame = div()
            .id(gpui::ElementId::Name(name.into()))
            .debug_selector(move || selector.clone())
            .role(Role::Button)
            .aria_label(format!(
                "{}, {place}, waiting {}: {spoken}",
                to.line.shown,
                waited(to.since)
            ))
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
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_waiting(&open, window, cx);
            }));
        let place_line = |words: String| {
            div()
                .min_w_0()
                .truncate()
                .text_points(text::SECONDARY)
                .text_color(rgb(color::MUTED))
                .child(words)
        };
        let age = div()
            .flex_none()
            .text_points(text::SECONDARY)
            .text_color(rgb(color::MUTED))
            .child(waited(to.since));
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
                .h(px(design.height(metric::TOUCH)))
                .overflow_hidden()
                .child(head(Some(format!("on screen · {place}"))))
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
        match form {
            Card::Full => {
                let room_for = if expanded { 0 } else { design.question_lines };
                let shown = question(to, room_for);
                let more = self.more(card, &shown, cx);
                frame
                    .py(px(metric::ROW_GAP))
                    .child(head(None))
                    .child(lines(shown.lines))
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
                frame
                    .py(px(metric::INLINE_GAP))
                    .child(head(Some(place)))
                    .child(
                        line(subject)
                            .font_weight(weight::MEDIUM)
                            .line_clamp(2)
                            .text_ellipsis(),
                    )
                    .children(refused)
                    .children(self.answers(card, design, room, cx))
                    .into_any_element()
            }
            Card::OneLine => {
                let (beside, answers) = self.inline_answers(card, design, room, cx);
                let (subject, _) = dense(to, text::SECONDARY, beside);
                let below = card.refused.clone().unwrap_or(subject);
                let words = div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .line_height(px(text::AGENT_LINE))
                    .child(
                        div()
                            .truncate()
                            .font_weight(weight::BOLD)
                            .child(to.line.shown.clone()),
                    )
                    .child(
                        div()
                            .line_clamp(2)
                            .text_ellipsis()
                            .text_size(drawn(text::SECONDARY))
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
                            .min_h(px(design.height(metric::TOUCH)))
                            .child(words)
                            .children(answers),
                    )
                    .into_any_element()
            }
        }
    }

    /// "3 more lines": what the card leaves out, and the tap that shows it.
    fn more(&self, card: &CardOf, shown: &Shown, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let words = match (shown.left, shown.above) {
            (0, false) => return None,
            (0, true) => "more above".to_owned(),
            (1, _) => "1 more line".to_owned(),
            (left, _) => format!("{left} more lines"),
        };
        let design = design::current();
        // Nothing marks the beginning: only the terminal has it all. And one
        // way to it is enough when the answers wait for it.
        if self.shell.attention.expanded.contains(card.id())
            || (design.answer_on_card && !design.cut_answers && shown.is_cut())
        {
            return None;
        }
        Some(self.more_button(card, words, cx))
    }

    fn more_button(&self, card: &CardOf, words: String, cx: &mut Context<Self>) -> Stateful<Div> {
        let design = design::current();
        let id = card.id().clone();
        let name = format!("attention-more-{}", control(&id));
        let selector = name.clone();
        div()
            .id(gpui::ElementId::Name(name.into()))
            .debug_selector(move || selector.clone())
            .role(Role::Button)
            .aria_label(format!("Show all of {}: {words}", card.to.line.shown))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .min_w(px(metric::TOUCH))
            .h(px(design.height(metric::TOUCH)))
            .px(px(metric::INLINE_GAP))
            .text_points(text::SECONDARY)
            .text_color(rgb(color::ACCENT))
            .child(words)
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.shell.attention.finger_up();
                this.shell.attention.expanded.insert(id.clone());
                cx.notify();
            }))
    }

    /// The answers of a one-line card, and the points they leave its words.
    fn inline_answers(
        &self,
        card: &CardOf,
        design: &Design,
        room: f32,
        cx: &mut Context<Self>,
    ) -> (f32, Vec<AnyElement>) {
        let choices = card.to.ask.as_ref().map(|ask| ask.choices.as_slice());
        let choices = choices.unwrap_or_default();
        if !design.answer_on_card {
            return (room, Vec::new());
        }
        let beside = room - 2. * metric::TOUCH;
        if choices.is_empty() {
            let reply = self.reply(card, design, "Open", cx);
            return (beside, vec![reply.into_any_element()]);
        }
        if let Phase::Held(key) = &card.phase {
            let undo = self.undo(card, key, design, cx).max_w(px(room - WORDS));
            return (WORDS, vec![undo.into_any_element()]);
        }
        let labels = label::labels(choices, true);
        let buttons = |indexes: &[usize], cx: &mut Context<Self>| -> Vec<AnyElement> {
            indexes
                .iter()
                .map(|index| {
                    let button = self.answer(card, *index, &labels[*index], design, cx);
                    button
                        .flex_none()
                        .justify_center()
                        .min_w(px(metric::TOUCH))
                        .into_any_element()
                })
                .collect()
        };
        let all: Vec<usize> = (0..choices.len()).collect();
        let (fits, words) = inline(choices, &labels, room);
        let cut = !design.cut_answers && dense(&card.to, text::SECONDARY, words).1;
        match if cut { Inline::None } else { fits } {
            Inline::All => (words, buttons(&all, cx)),
            Inline::Ends => {
                let mut row = buttons(&[0, choices.len() - 1], cx);
                row.push(self.more_button(card, "⋯".into(), cx).into_any_element());
                (words, row)
            }
            Inline::None => {
                let words = format!("{} answers", choices.len());
                let more = self.more_button(card, words, cx);
                let more = more
                    .rounded(px(radius::CONTROL))
                    .bg(Hsla::from(tint::SELECTED));
                (beside, vec![more.into_any_element()])
            }
        }
    }

    /// The buttons under a question: beside each other while their words
    /// fit, else below each other. An answered card keeps its height.
    fn answers(
        &self,
        card: &CardOf,
        design: &Design,
        room: f32,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !design.answer_on_card {
            return None;
        }
        let choices = match &card.to.ask {
            Some(ask) if !ask.choices.is_empty() => &ask.choices,
            read => {
                let words = if read.is_some() {
                    "Open to reply"
                } else {
                    "Open"
                };
                return Some(
                    self.reply(card, design, words, cx)
                        .w_full()
                        .into_any_element(),
                );
            }
        };
        let expanded = self.shell.attention.expanded.contains(card.id());
        let cut = match design.card {
            _ if expanded || design.cut_answers => false,
            Card::Full => question(&card.to, design.question_lines).is_cut(),
            _ => dense(&card.to, design.question_size, room).1,
        };
        if cut {
            let all = self.more_button(card, "Show all to answer".into(), cx);
            let fill = Hsla::from(tint::SELECTED);
            return Some(
                all.w_full()
                    .rounded(px(radius::CONTROL))
                    .bg(fill)
                    .into_any_element(),
            );
        }
        let labels = label::labels(choices, design.labels == Labels::Clause && !expanded);
        let gaps = metric::TIGHT_GAP * (choices.len() - 1) as f32;
        let around = |(choice, words): (&Choice, &String)| {
            let key = label::key(choice).map_or(0., |_| KEY);
            (
                words.clone(),
                2. * (metric::INLINE_GAP + metric::LINE) + key,
            )
        };
        let words: Vec<_> = choices.iter().zip(&labels).map(around).collect();
        let described = choices.iter().any(|choice| !choice.detail.is_empty());
        let widths = (!design.stacked_buttons && !(described && design.card == Card::Full))
            .then(|| {
                let room = (room - gaps, BUTTON_ROWS);
                label::widths(&words, text::BASE, room, design.first_wider)
            })
            .flatten();
        let stacked = widths.is_none();
        let buttons = (0..choices.len()).map(|index| {
            let button = self.answer(card, index, &labels[index], design, cx);
            match &widths {
                Some(widths) => button.w(px(widths[index])).justify_center(),
                None => button
                    .w_full()
                    .when(design.first_wider && index == 0, |button| {
                        button.min_h(px(design.height(design.button_height * 1.3)))
                    }),
            }
        });
        let buttons: Vec<_> = buttons.collect();
        let row = div()
            .relative()
            .flex()
            .w_full()
            .gap(px(metric::TIGHT_GAP))
            .when(stacked, |row| row.flex_col())
            .children(buttons);
        let undo = match &card.phase {
            Phase::Held(key) => Some(self.undo(card, key, design, cx).absolute().inset_0()),
            _ => None,
        };
        Some(row.children(undo).into_any_element())
    }

    fn answer(
        &self,
        card: &CardOf,
        index: usize,
        words: &str,
        design: &Design,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let to = &card.to;
        let choice = &to.ask.as_ref().map_or(&[][..], |ask| &ask.choices)[index];
        let name = format!("attention-answer-{}-{}", control(card.id()), choice.key);
        let selector = name.clone();
        let guard = Duration::from_millis(design.guard_ms);
        let ready = card.phase == Phase::Open
            && self
                .shell
                .attention
                .stands(card.id(), guard, Instant::now());
        let chosen = card.phase == Phase::Answered(choice.key.clone());
        let expanded = self.shell.attention.expanded.contains(card.id());
        let numbered = design.card != Card::OneLine || expanded;
        let ink = if ready || chosen {
            color::TEXT
        } else {
            color::DISABLED
        };
        let (answered, pressed) = (to.clone(), choice.key.clone());
        div()
            .id(gpui::ElementId::Name(name.into()))
            .debug_selector(move || selector.clone())
            .role(Role::Button)
            .aria_label(format!("Answer {}: {}", to.line.shown, choice.label))
            .flex()
            .items_center()
            .gap(px(metric::TIGHT_GAP))
            .min_w_0()
            .min_h(px(design.height(design.button_height)))
            .px(px(metric::INLINE_GAP))
            .rounded(px(radius::CONTROL))
            .border_1()
            .text_points(text::BASE)
            .font_weight(weight::MEDIUM)
            .text_color(rgb(ink))
            .map(|button| {
                // An answer that outlives its question is drawn hollow.
                if choice.lasts() && !chosen {
                    button.border_color(rgb(color::DISABLED))
                } else {
                    let fill = if chosen {
                        tint::SELECTION
                    } else {
                        tint::SELECTED
                    };
                    button
                        .border_color(gpui::transparent_black())
                        .bg(Hsla::from(fill))
                }
            })
            .map(|button| match design.tiny_targets {
                true => button.h(px(design.height(0.))).overflow_hidden(),
                false => button.py(px(metric::SEGMENT_INSET)),
            })
            .children(label::key(choice).filter(|_| numbered).map(|key| {
                div()
                    .flex_none()
                    .min_w(px(KEY - metric::TIGHT_GAP))
                    .text_points(text::SMALL)
                    .text_color(rgb(if ready { color::MUTED } else { color::DISABLED }))
                    .child(key.to_owned())
            }))
            .child(div().min_w_0().child(words.to_owned()).when(
                !choice.detail.is_empty() && design.card == Card::Full,
                |words| {
                    words.child(
                        div()
                            .text_points(text::SECONDARY)
                            .font_weight(weight::REGULAR)
                            .text_color(rgb(color::MUTED))
                            .child(choice.detail.clone()),
                    )
                },
            ))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.answer_waiting(&answered, &pressed, cx);
            }))
    }

    /// A question without buttons is answered in its terminal.
    fn reply(
        &self,
        card: &CardOf,
        design: &Design,
        words: &'static str,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let name = format!("attention-reply-{}", control(card.id()));
        let selector = name.clone();
        let to = card.to.clone();
        div()
            .id(gpui::ElementId::Name(name.into()))
            .debug_selector(move || selector.clone())
            .role(Role::Button)
            .aria_label(format!("Open {} to reply", to.line.shown))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .h(px(design.height(design.button_height)))
            .px(px(metric::INSET))
            .rounded(px(radius::CONTROL))
            .bg(Hsla::from(tint::SELECTED))
            .text_points(text::BASE)
            .font_weight(weight::MEDIUM)
            .child(words)
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.open_waiting(&to, window, cx);
            }))
    }

    /// Takes the answer back before it is typed.
    pub(super) fn undo(
        &self,
        card: &CardOf,
        key: &str,
        design: &Design,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let name = format!("attention-undo-{}", control(card.id()));
        let selector = name.clone();
        let choices = card.to.ask.iter().flat_map(|ask| &ask.choices);
        let chosen = choices.filter(|choice| choice.key == key);
        let words = chosen.map(|choice| choice.label.clone()).next();
        let words = words.unwrap_or_default();
        let id = card.id().clone();
        div()
            .id(gpui::ElementId::Name(name.into()))
            .debug_selector(move || selector.clone())
            .role(Role::Button)
            .aria_label(format!("Undo {words} for {}", card.to.line.shown))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(metric::INLINE_GAP))
            .min_h(px(design.height(design.button_height)))
            .px(px(metric::INSET))
            .rounded(px(radius::CONTROL))
            .border_1()
            .border_color(rgb(color::ACCENT))
            .bg(rgb(color::SURFACE))
            .text_points(text::BASE)
            .child(
                div()
                    .flex_none()
                    .font_weight(weight::BOLD)
                    .text_color(rgb(color::ACCENT))
                    .child("Undo"),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(rgb(color::MUTED))
                    .child(words),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.shell.attention.finger_up();
                this.shell.attention.undo(&id);
                cx.notify();
            }))
    }
}
