//! One waiting agent as a card: who, what it asks, and a button for every
//! answer its terminal offers. `inbox` and `bar` place the cards.
use super::{
    CardOf, Phase, Waiting,
    buttons::dense,
    fitting::{Hidden, Look, count_height},
};
use crate::{
    app::Smoke,
    core::ask::{Ask, Choice, Sent, Shown, names_a_tool},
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
    read(to, |ask| ask.shown(room))
}

/// Every line that can belong to the question.
pub(super) fn whole(to: &Waiting) -> Shown {
    read(to, Ask::all)
}

fn read(to: &Waiting, shown: impl Fn(&Ask) -> Shown) -> Shown {
    match &to.ask {
        Some(ask) if !ask.lines.is_empty() => match design::current().question_form {
            QuestionForm::Whole => shown(ask),
            QuestionForm::Facts => shown(&ask.without_input()),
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
        Some(facts) => format!("{} {}", facts.verb, facts.in_a_line()),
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

    /// The answers its terminal offers.
    pub(super) fn choices(&self) -> &[Choice] {
        self.to.ask.as_ref().map_or(&[], |ask| &ask.choices)
    }

    /// Of all that changes the card's height or what its buttons do.
    pub(super) fn print(&self, expanded: bool) -> u64 {
        let mut hasher = DefaultHasher::new();
        let open = self.phase == Phase::Open;
        (open, &self.refused, &self.to.report, self.words(expanded)).hash(&mut hasher);
        // Whom a tap would answer.
        for member in &self.with {
            member.out.hash(&mut hasher);
        }
        hasher.finish()
    }

    /// Of its question and answers alone: what was read of it.
    pub(super) fn words(&self, expanded: bool) -> u64 {
        let mut hasher = DefaultHasher::new();
        expanded.hash(&mut hasher);
        for member in &self.with {
            control(&member.to.line.row.identity).hash(&mut hasher);
        }
        // What the rows say of them: that is what an answer depends on.
        self.places.hash(&mut hasher);
        if let Some(ask) = &self.to.ask {
            match super::facts::of(&self.to) {
                Some(facts) => facts.hash(&mut hasher),
                None if expanded => ask.all().lines.hash(&mut hasher),
                None => {
                    let shown = ask.shown(0);
                    (shown.lines, shown.left, shown.above).hash(&mut hasher);
                }
            }
            for choice in &ask.choices {
                (&choice.key, &choice.label, &choice.detail).hash(&mut hasher);
            }
        }
        hasher.finish()
    }
}

/// How much of a docked question is out of sight, in lines `row` points high.
fn place_in(hidden: Hidden, row: f32) -> String {
    let told = |points: f32, place: &str| match ((points - 1.) / row).ceil() as usize {
        0 => None,
        1 => Some(format!("1 line {place}")),
        lines => Some(format!("{lines} lines {place}")),
    };
    let (above, below) = (told(hidden.above, "above"), told(hidden.below, "below"));
    let words: Vec<String> = above.into_iter().chain(below).collect();
    words.join(" · ")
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

    /// Whether something lies over the cards that takes their taps and goes
    /// with one: a sheet, the palette, the search, a menu or the panel of a
    /// narrow window. A double tap beside it closes it and lands on a card.
    pub(in crate::shell) fn covers_cards(&self) -> bool {
        self.input_modal()
            || self.actions.palette.is_open()
            || self.search_open()
            || self.shell.frame.overflow_open
            || self.shell.rail.menu_open()
            || self.compact_panel_open()
    }

    /// Cards below each other in `width` points, noting where each stands.
    pub(super) fn draw_cards(
        &mut self,
        cards: &[CardOf],
        width: f32,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        self.draw_cards_as(&design::current(), cards, (width, None), cx)
    }

    /// The same in another form than the design's own, and the docked one as
    /// it fits.
    pub(super) fn draw_cards_as(
        &mut self,
        design: &Design,
        cards: &[CardOf],
        (width, look): (f32, Option<Look>),
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let now = Instant::now();
        let covered = self.covers_cards();
        let attention = &mut self.shell.attention;
        let placed = cards.iter().map(|card| {
            let expanded = attention.expanded.contains(card.id());
            // The answers of a long question come when its end was read.
            let reads_on = attention.reads_on(card.id());
            let mut hasher = DefaultHasher::new();
            (card.print(expanded), reads_on, covered).hash(&mut hasher);
            (card.id().clone(), hasher.finish())
        });
        let placed = placed.collect();
        let guard = Duration::from_millis(design.guard_ms);
        if attention.draws(placed, now) && !guard.is_zero() {
            self.wake_attention(guard, cx);
        }
        cards
            .iter()
            .map(|card| {
                let expanded = self.shell.attention.expanded.contains(card.id());
                let look = look.unwrap_or_else(|| Look::of(expanded));
                self.card(card, design, (width, look), cx)
            })
            .collect()
    }

    pub(super) fn card(
        &self,
        card: &CardOf,
        design: &Design,
        (width, look): (f32, Look),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (id, to) = (card.id(), &card.to);
        let shared = card.is_shared();
        let shown_now = card.is_of(|id| self.shows_agent(id));
        let expanded = look.expanded;
        let slim = shown_now && !shared && design.on_screen == OnScreen::Slim && !expanded;
        let form = if expanded { Card::Full } else { design.card };
        // The rows of a shared card have their places.
        let place = match shared {
            true => String::new(),
            false => to.line.place(&self.setup.host_name(&id.host)),
        };
        let room = super::inbox::card_room(width);
        let risk = super::facts::risk(to).map(|risk| format!("{}. ", risk.words()));
        let spoken = whole(to).lines.join(" ");
        let spoken = format!("{}{spoken}", risk.unwrap_or_default());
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
            .aria_label(card.title())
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
            .children(crate::measure::of_agent(
                crate::measure::places::DOCK_CARD,
                id,
            ))
            .children(flash.map(|light| light.rounded(px(radius::CARD))))
            .on_click(cx.listener(move |this, _, window, cx| {
                if !shared {
                    this.tap_card(&open, line_of_dock, window, cx);
                }
            }));
        // VoiceOver reads this part as one button beside the answers; a finger
        // may land anywhere on the card.
        let open = to.clone();
        let words = div()
            .id("attention-words")
            .role(Role::Button)
            .aria_label(match shared {
                true => format!("{}, waiting {}: {spoken}", card.title(), waited(to.since)),
                false => format!(
                    "Open {}, {place}, waiting {}: {spoken}",
                    to.line.shown,
                    waited(to.since)
                ),
            })
            .flex()
            .flex_col()
            .gap(px(metric::TIGHT_GAP))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                // Whose terminal it would open nobody can tell.
                if !shared {
                    this.tap_card(&open, line_of_dock, window, cx);
                }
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
                        .child(card.title()),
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
                .child(match words.is_empty() {
                    true => "\u{a0}".to_owned(),
                    false => words,
                })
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
        let reading = Some(&self.shell.attention.reading);
        let reading = reading.filter(|_| docked && !line_of_dock && form == Card::Full);
        // In the dock the words have what the name, the mark and the answers
        // leave: these stand still while a long question scrolls.
        let within = |words: gpui::Div| match reading {
            Some(_) if look.is_bare() => div().into_any_element(),
            Some(reading) => div()
                .id("attention-text")
                .debug_selector(|| "attention-text".into())
                .w_full()
                .min_h_0()
                .flex_initial()
                .overflow_y_scroll()
                .track_scroll(&reading.scroll)
                .child(words)
                .into_any_element(),
            None => words.into_any_element(),
        };
        // The name stands at the top of the dock and the answers at its bottom,
        // whatever is between them.
        let fills = reading.is_some() && design.question_form == QuestionForm::Facts;
        let frame = frame.when(docked, |frame| frame.overflow_hidden());
        let frame = frame.when(reading.is_some(), |frame| frame.min_h_0().flex_initial());
        let frame = frame.when(fills, |frame| frame.flex_grow_1());
        // Nothing of them lies over the answers, however little room there is.
        let words = words.when(reading.is_some(), |words| {
            words.min_h_0().flex_initial().overflow_hidden()
        });
        let words = words.when(fills, |words| words.flex_grow_1());
        let place_row = look.hidden.filter(|_| reading.is_some()).map(|hidden| {
            div()
                .debug_selector(|| "attention-hidden".into())
                .flex_none()
                .h(px(count_height()))
                .text_points(text::SECONDARY)
                .text_color(rgb(color::YELLOW))
                .child(place_in(hidden, super::facts::row(to, design)))
        });
        let wide = room >= super::verbs::WIDE;
        let members = (form == Card::Full).then(|| self.members(card, design, cx));
        let members = members.flatten();
        let known = (form == Card::Full).then_some(to);
        let known = known.and_then(|to| super::facts::Form::of(to, design, room, expanded));
        if let Some(form) = known {
            let rest = self.rest(card, &form.shown(), look, cx);
            // The name comes first where both have no room.
            let (beside, below) = match wide {
                _ if shared => (None, self.common_place(card, design)),
                true => (Some(place), None),
                false => (None, Some(place_line(place).flex_none())),
            };
            return frame
                .py(px(metric::ROW_GAP))
                .child(
                    words
                        .child(head(beside).flex_none())
                        .children(below)
                        .child(form.head(design))
                        .children(place_row)
                        .child(within(form.draw(design).children(members))),
                )
                .children(rest.map(|rest| div().flex().flex_none().justify_end().child(rest)))
                .children(refused)
                .children(self.answers(card, design, (room, look), cx))
                .into_any_element();
        }
        let mark = super::facts::marked(to).map(|mark| div().flex().flex_none().child(mark));
        match form {
            Card::Full => {
                let shown = match expanded {
                    true => whole(to),
                    false => question(to, design.question_lines),
                };
                let rest = self.rest(card, &shown, look, cx);
                let row = |place: Option<gpui::Div>| {
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_between()
                        .gap(px(metric::INLINE_GAP))
                        .children(place)
                };
                // In the facts form the place is where that form has it.
                let (beside, above, below) = match design.question_form {
                    _ if shared => (None, self.common_place(card, design), None),
                    QuestionForm::Whole => (None, None, Some(row(Some(place_line(place))))),
                    QuestionForm::Facts if wide => (Some(place), None, None),
                    QuestionForm::Facts => (None, Some(place_line(place).flex_none()), None),
                };
                let below = match rest {
                    Some(rest) => {
                        Some(below.unwrap_or_else(|| row(None).justify_end()).child(rest))
                    }
                    None => below,
                };
                frame
                    .py(px(metric::ROW_GAP))
                    .child(
                        words
                            .child(head(beside).flex_none())
                            .children(above)
                            .children(mark)
                            .children(place_row)
                            .child(within(lines(shown.lines).flex_none().children(members))),
                    )
                    .children(below)
                    .children(refused)
                    .children(self.answers(card, design, (room, look), cx))
                    .into_any_element()
            }
            Card::TwoLines => {
                let (subject, cut) = dense(to, design.question_size, room);
                frame
                    .py(px(metric::INLINE_GAP))
                    .child(
                        words.child(head(Some(place))).children(mark).child(
                            line(subject)
                                .font_weight(weight::MEDIUM)
                                .when(cut, |line| line.line_clamp(2).text_ellipsis()),
                        ),
                    )
                    .children(refused)
                    .children(self.answers(card, design, (room, look), cx))
                    .into_any_element()
            }
            Card::OneLine => {
                let (beside, answers) = self.inline_answers(card, design, (room, look), cx);
                let (subject, cut) = dense(to, super::facts::small(design), beside);
                let cut = cut || card.refused.is_some();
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
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(weight::BOLD)
                                    .child(card.title()),
                            )
                            .children(super::facts::marked(to)),
                    )
                    .child(
                        div()
                            .when(cut, |line| line.line_clamp(2).text_ellipsis())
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
                            .min_h(px(match line_of_dock {
                                true => super::inbox::line_height(design),
                                false => metric::TOUCH,
                            }))
                            .child(words)
                            .children(answers),
                    )
                    .into_any_element()
            }
        }
    }
}
