//! Everything the owner presses (docs/answer-deck-screen.md, sections 2 and
//! 3): the recommendation in an area of its own that no agent text can
//! enter, the row that says what happens, and the choices from the bottom
//! up. The area never scrolls, and each part keeps its place on every card.
use super::{
    tap::Tap,
    view::{Class, Frame, LABEL_LINES, Look, button, button_as},
    words,
};
use crate::{
    app::Smoke,
    ask::{
        deck::{
            Content, Item, Said, Standing, Target, Void,
            press::{Numbered, Press, numbered, recommended, ticks},
        },
        ledger::State,
        model::{Card, Choice, Reply, Style, Then, Warning, Why},
    },
    qa_ax::ids,
    shell::{
        style::{color, metric, radius, text, tint, weight},
        text_size::TextPoints as _,
    },
};
use gpui::{AnyElement, Context, Div, Rgba, Role, div, prelude::*, px, rgb};
use std::time::Instant;

const COLUMN: f32 = 360.;
const NARROW_COLUMN: f32 = 340.;
/// Below this width the column is the narrower one.
const COLUMN_FROM: f32 = 1300.;
const PANEL: f32 = 320.;
/// A panel below gets one more choice from this height on.
const PANEL_FROM: f32 = 1000.;
/// A narrow window's panel takes at most this much of the height.
const PANEL_SHARE: f32 = 0.62;
const NARROW_PANEL: f32 = 380.;
/// The recommendation in the column, by the height that is there: more of
/// its reason, and still room for four choices.
const RECOMMENDATION: [(f32, f32); 3] = [(800., 236.), (620., 196.), (0., 176.)];
/// The recommendation in two lines, where there is no room for more.
pub(super) const HEADLINE: f32 = 60.;
const CONFIRM: f32 = 56.;
const ACTIONS: f32 = metric::TOUCH;
const CHOICE: f32 = 60.;
/// Three lines of it fit a choice.
const LABEL_LINE: f32 = 18.;
const OPTION: f32 = 72.;
/// The least its label and two lines of description fit in.
const TIGHT_OPTION: f32 = 64.;
const LOW_CHOICE: f32 = 48.;
/// In a narrow window the evidence needs every line.
const NARROW_CHOICE: f32 = metric::TOUCH;
const GAP: f32 = metric::INLINE_GAP;
const PADDING: f32 = metric::INSET;
/// Beside the choices: what the terminal warns of, and paths outside.
const ALERTS: f32 = 44.;
const STEPS: f32 = metric::TOUCH;
const KEYCAP: f32 = 24.;

/// The QA mark of the button at place `index`.
fn choice_mark(index: usize) -> Option<AnyElement> {
    const LABEL: &str = "Choice";
    match index {
        0 => crate::qa_ax::mark(ids::DECK_CHOICE_1, LABEL),
        1 => crate::qa_ax::mark(ids::DECK_CHOICE_2, LABEL),
        2 => crate::qa_ax::mark(ids::DECK_CHOICE_3, LABEL),
        3 => crate::qa_ax::mark(ids::DECK_CHOICE_4, LABEL),
        4 => crate::qa_ax::mark(ids::DECK_CHOICE_5, LABEL),
        5 => crate::qa_ax::mark(ids::DECK_CHOICE_6, LABEL),
        _ => None,
    }
}

/// What one button of the choices shows.
struct Shown {
    label: String,
    detail: String,
    lasting: bool,
    picked: bool,
    suggested: bool,
}

impl Smoke {
    pub(super) fn deck_decision(
        &self,
        item: &Item,
        frame: Frame,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let typing = self.shell.deck.deck.draft().typing.clone();
        let area = div()
            .id("answer-deck-decision")
            .debug_selector(|| "answer-deck-decision".into())
            .relative()
            .flex_none()
            .overflow_hidden()
            .bg(rgb(color::SURFACE))
            .border_color(rgb(color::RAISED))
            .child(self.watch_deck_decision(cx));
        let panel = match frame.class {
            Class::Wide => 0.,
            Class::Stacked if frame.body >= PANEL_FROM => PANEL + LOW_CHOICE + GAP,
            Class::Stacked => PANEL,
            Class::Narrow => NARROW_PANEL.min(frame.body * PANEL_SHARE),
        };
        if let (Content::Question { card, .. }, Some(target)) = (&item.content, typing) {
            let writing = self.deck_writing(item, card, &target, cx);
            return match frame.class {
                Class::Wide => area.border_l_1().w(px(column(frame.width))).h_full(),
                Class::Stacked | Class::Narrow => area.border_t_1().w_full(),
            }
            .child(writing)
            .into_any_element();
        }
        // The space between the buttons presses nothing.
        let area = area.child(self.deck_tap(Tap::Nowhere, cx));
        let confirm = self.deck_confirm_row(item, cx);
        let actions = self.deck_actions(item, cx);
        let column = |height: f32| {
            div()
                .flex()
                .flex_col()
                .h(px(height))
                .gap(px(GAP))
                .p(px(PADDING))
        };
        match frame.class {
            Class::Wide => {
                let high = RECOMMENDATION.iter().find(|(from, _)| frame.body >= *from);
                let high = high.map_or(0., |(_, height)| *height);
                let fixed = high + CONFIRM + ACTIONS + 3. * GAP + 2. * PADDING;
                let choices = self.deck_choices(item, frame, frame.body - fixed, cx);
                area.border_l_1().w(px(column_width(frame))).h_full().child(
                    column(frame.body)
                        .child(self.deck_recommendation(item, high, cx))
                        .child(confirm)
                        .child(choices)
                        .child(actions),
                )
            }
            Class::Stacked => {
                let choices =
                    self.deck_choices(item, frame, panel - CONFIRM - GAP - 2. * PADDING, cx);
                let height = panel - ACTIONS - GAP - 2. * PADDING;
                area.border_t_1()
                    .w_full()
                    .h(px(panel))
                    .flex()
                    .child(
                        column(panel)
                            .flex_1()
                            .min_w_0()
                            .child(self.deck_recommendation(item, height, cx))
                            .child(actions),
                    )
                    .child(
                        column(panel)
                            .flex_1()
                            .min_w_0()
                            .child(confirm)
                            .child(choices),
                    )
            }
            Class::Narrow => {
                // One row for both, so four choices stand on one page: what
                // comes next is said in the place of the recommendation.
                let fixed = HEADLINE + ACTIONS + 2. * GAP + 2. * PADDING;
                let choices = self.deck_choices(item, frame, panel - fixed, cx);
                let first = if self.deck_row_speaks(item) {
                    div()
                        .flex_none()
                        .h(px(HEADLINE))
                        .flex()
                        .flex_col()
                        .justify_center()
                        .child(confirm)
                        .into_any_element()
                } else {
                    self.deck_recommendation(item, HEADLINE, cx)
                };
                area.border_t_1()
                    .w_full()
                    .h(px(panel))
                    .child(column(panel).child(first).child(choices).child(actions))
            }
        }
        .into_any_element()
    }

    /// Whether the row of `deck_confirm_row` has anything to say.
    fn deck_row_speaks(&self, item: &Item) -> bool {
        let deck = &self.shell.deck.deck;
        let set = item.drawn().is_some()
            && item
                .card()
                .is_some_and(|card| card.is_form() && !card.is_single());
        set || deck
            .front()
            .is_some_and(|front| front.standing != Standing::Live)
            || deck.armed(Instant::now()).is_some()
            || matches!(item.content, Content::Undelivered { .. })
            || self.deck_hint().is_some()
    }

    /// One row that always says what comes next: the second step, why
    /// nothing can be pressed, or what sends a set.
    fn deck_confirm_row(&self, item: &Item, cx: &mut Context<Self>) -> AnyElement {
        let deck = &self.shell.deck.deck;
        let row = div()
            .id("answer-deck-confirm-row")
            .debug_selector(|| "answer-deck-confirm-row".into())
            .flex_none()
            .h(px(CONFIRM))
            .flex()
            .items_center()
            .gap(px(GAP));
        let line = |line: String, ink: u32| {
            div()
                .flex_1()
                .min_w_0()
                .line_clamp(3)
                .text_ellipsis()
                .text_color(rgb(ink))
                .child(line)
        };
        let Some(front) = deck.front() else {
            return row.into_any_element();
        };
        match front.standing {
            Standing::Checking => {
                let host = self.setup.host_name(item.host()).display().to_owned();
                return row
                    .child(line(
                        words::with("answer-deck-checking", "host", &host),
                        color::YELLOW,
                    ))
                    .into_any_element();
            }
            Standing::Void(void) => {
                let why = words::text(match void {
                    Void::Changed => "answer-deck-void-changed",
                    Void::Elsewhere => "answer-deck-void-elsewhere",
                    Void::Released => "answer-deck-void-released",
                    Void::Gone => "answer-deck-void-gone",
                    Void::Answer(State::Received | State::Applied) => "answer-deck-void-delivered",
                    Void::Answer(State::Superseded(Why::Terminal)) => "answer-deck-void-superseded",
                    Void::Answer(State::Superseded(Why::Gone)) => "answer-deck-void-gone-agent",
                    Void::Answer(State::Superseded(Why::Unused)) => "answer-deck-void-unused",
                    Void::Answer(State::Superseded(Why::Unsaid)) => "answer-deck-void-no-effect",
                    Void::Answer(State::Sent) => "answer-deck-void-written",
                    Void::Answer(State::TakenBack) => "answer-deck-void-taken-back",
                    Void::Answer(State::NotSent(_) | State::Changed | State::Returned) => {
                        "answer-deck-void-not-sent"
                    }
                    Void::Answer(_) => "answer-deck-void-settled",
                });
                return row
                    .child(line(why, color::YELLOW))
                    .child(
                        button(
                            "answer-deck-next",
                            words::text("answer-deck-next"),
                            Look::Main,
                        )
                        .child(self.deck_tap(Tap::Next, cx))
                        .children(crate::qa_ax::mark(ids::DECK_NEXT, "Next")),
                    )
                    .into_any_element();
            }
            Standing::Live => {}
        }
        if let Some(armed) = deck.armed(Instant::now()) {
            return row
                .child(line(words::caution(armed.caution), color::YELLOW))
                .child(
                    button_as(
                        "answer-deck-confirm".into(),
                        "answer-deck-confirm",
                        words::with("answer-deck-confirm", "choice", armed.answer_label()),
                        Look::Confirm,
                        None,
                    )
                    .max_w(gpui::relative(0.6))
                    .overflow_hidden()
                    .child(self.deck_tap(Tap::Press(Press::Confirm), cx))
                    .children(crate::qa_ax::mark(ids::DECK_CONFIRM, "Confirm")),
                )
                .into_any_element();
        }
        if let Content::Undelivered { can_take_back, .. } = &item.content {
            // The question is written back over the connection to its host.
            if *can_take_back && !self.shell.deck.links.reads(item.host()) {
                let host = self.setup.host_name(item.host()).display().to_owned();
                let why = words::with("answer-deck-take-back-away", "host", &host);
                return row.child(line(why, color::YELLOW)).into_any_element();
            }
            return row
                .when(*can_take_back, |row| {
                    row.child(
                        button(
                            "answer-deck-take-back",
                            words::text("answer-deck-take-back"),
                            Look::Main,
                        )
                        .child(self.deck_tap(Tap::TakeBack, cx))
                        .children(crate::qa_ax::mark(ids::DECK_TAKE_BACK, "Take back")),
                    )
                })
                .into_any_element();
        }
        let hint = self.deck_hint();
        let set = item
            .card()
            .filter(|card| item.drawn().is_some() && card.is_form() && !card.is_single());
        if let Some(card) = set {
            let ready = deck.draft().complete(card);
            let look = if ready { Look::Main } else { Look::Quiet };
            let answers = ticks(card, &deck.draft().answers());
            let label = words::with("answer-deck-submit", "answers", &answers);
            let said = ready
                .then(|| self.deck_said(Said::Ticks(answers.clone()), &label, LABEL_LINES, cx));
            return row
                .child(
                    button_as(
                        "answer-deck-submit".into(),
                        "answer-deck-submit",
                        label,
                        look,
                        said,
                    )
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .child(self.deck_tap(Tap::Press(Press::Submit), cx))
                    .children(crate::qa_ax::mark(ids::DECK_SUBMIT, "Send")),
                )
                .children(hint.map(|hint| line(hint, color::YELLOW)))
                .into_any_element();
        }
        row.children(hint.map(|hint| {
            line(hint, color::YELLOW)
                .id("answer-deck-hint")
                .debug_selector(|| "answer-deck-hint".into())
        }))
        .into_any_element()
    }

    fn deck_hint(&self) -> Option<String> {
        self.shell
            .deck
            .visit
            .as_ref()
            .and_then(|visit| visit.hint.clone())
    }

    /// The choices, from the bottom of `space` up. What does not fit is on
    /// the next page.
    fn deck_choices(
        &self,
        item: &Item,
        frame: Frame,
        space: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let base = div().flex_1().min_h_0().flex().flex_col().gap(px(GAP));
        let live = self
            .shell
            .deck
            .deck
            .front()
            .is_some_and(|front| front.standing == Standing::Live);
        let card = match &item.content {
            Content::Question { card, .. } if live => card,
            _ => return base.into_any_element(),
        };
        let draft = self.shell.deck.deck.draft();
        let page = self.shell.deck.deck.page();
        let numbered = numbered(card, draft.active);
        let alerts = alerts(card);
        let steps = card.is_form() && card.question.asks.len() > 1;
        let described = card.is_form()
            && card
                .question
                .asks
                .get(draft.active)
                .is_some_and(|ask| ask.options.iter().any(|o| !o.description.is_empty()));
        let height = match frame.class {
            Class::Wide if described => OPTION,
            Class::Wide => CHOICE,
            Class::Stacked => LOW_CHOICE,
            Class::Narrow => NARROW_CHOICE,
        };
        let mut left = space;
        left -= if alerts.is_empty() { 0. } else { ALERTS + GAP };
        left -= if steps { STEPS + GAP } else { 0. };
        let fit = |height: f32| (((left + GAP) / (height + GAP)).floor() as usize).max(2);
        // Tighter when that brings one more of them on the page.
        let tight =
            height == OPTION && numbered.len() > fit(OPTION) && fit(TIGHT_OPTION) > fit(OPTION);
        let height = if tight { TIGHT_OPTION } else { height };
        let fit = fit(height);
        let (from, to) = page_of(numbered.len(), fit, page);
        let more = numbered.len() - (to - from);
        let suggestion = item
            .recommendation()
            .and_then(|made| recommended(card, made));
        let shown = numbered[from..to]
            .iter()
            .enumerate()
            .map(|(place, button)| {
                let shown = self.shown_choice(card, button, suggestion.as_ref());
                self.deck_choice(from + place, button, shown, height, cx)
            });
        let shown = shown.collect::<Vec<_>>();
        // The first of them, and the rest one press away.
        let more_alerts = alerts.len().saturating_sub(1);
        base.children(alerts.into_iter().next().map(|first| {
            div()
                .id("answer-deck-alerts")
                .debug_selector(|| "answer-deck-alerts".into())
                .relative()
                .flex_none()
                .h(px(ALERTS))
                .flex()
                .items_center()
                .gap(px(GAP))
                .pl(px(metric::SMALL_INSET))
                .border_l_2()
                .border_color(rgb(color::YELLOW))
                .text_color(rgb(color::YELLOW))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .line_clamp(2)
                        .text_ellipsis()
                        .child(first),
                )
                .children((more_alerts > 0).then(|| {
                    div()
                        .flex_none()
                        .child(words::count("answer-deck-notes-more", more_alerts))
                }))
                .child(self.deck_tap(Tap::Alerts, cx))
                .children(crate::qa_ax::mark(ids::DECK_ALERTS, "Alerts"))
        }))
        .child(div().flex_1())
        .when(steps, |base| base.child(self.deck_steps(card, cx)))
        .children(shown)
        .when(more > 0, |base| {
            base.child(
                button(
                    "answer-deck-more",
                    words::count("answer-deck-more-choices", more),
                    Look::Quiet,
                )
                .h(px(height))
                .child(self.deck_tap(Tap::MoreChoices, cx))
                .children(crate::qa_ax::mark(ids::DECK_MORE, "More choices")),
            )
        })
        .into_any_element()
    }

    fn shown_choice(&self, card: &Card, button: &Numbered, suggestion: Option<&Reply>) -> Shown {
        let draft = self.shell.deck.deck.draft();
        match &button.press {
            Press::Option { ask, option } => {
                let asked = card.question.asks.get(*ask);
                let shown = asked.and_then(|asked| asked.options.get(*option));
                let suggested = suggestion
                    .and_then(|reply| reply.answers.get(*ask))
                    .is_some_and(|given| given.options.contains(option));
                Shown {
                    label: shown.map_or_else(String::new, |shown| shown.label.clone()),
                    detail: shown.map_or_else(String::new, |shown| shown.description.clone()),
                    lasting: false,
                    picked: draft.picked(*ask, *option),
                    suggested,
                }
            }
            Press::Choice(key) => {
                let Some(choice) = card.choice(key) else {
                    return Shown {
                        label: String::new(),
                        detail: String::new(),
                        lasting: false,
                        picked: false,
                        suggested: false,
                    };
                };
                let suggested = suggestion.is_some_and(|reply| reply.choice == *key);
                // What goes with it is written in full in the box above, and
                // goes out with one press; otherwise the field opens first.
                let deck = &self.shell.deck.deck;
                let drafted = suggested
                    && choice.text
                    && !deck.has_words()
                    && deck.said(&Said::Suggestion)
                    && deck.said(&Said::Words);
                let (unseen, _) = self.shell.deck.deck.unseen();
                Shown {
                    label: if drafted {
                        words::text("answer-deck-tell-drafted")
                    } else {
                        choice.label.clone()
                    },
                    detail: detail(choice, drafted, unseen),
                    lasting: choice.style == Style::Danger,
                    picked: false,
                    suggested,
                }
            }
            _ => Shown {
                label: String::new(),
                detail: String::new(),
                lasting: false,
                picked: false,
                suggested: false,
            },
        }
    }

    /// One of the agent's choices with the digit that presses it. A full
    /// digit is the agent's own number, an outlined one only a place.
    fn deck_choice(
        &self,
        place: usize,
        button: &Numbered,
        shown: Shown,
        height: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tap = Tap::Press(button.press.clone());
        let armed = self
            .shell
            .deck
            .deck
            .armed(Instant::now())
            .is_some_and(|armed| armed.press == button.press);
        let fill = if armed || shown.picked || self.deck_is_down(&tap) {
            Rgba::from(tint::SELECTED)
        } else {
            rgb(color::RAISED)
        };
        let edge = if armed || shown.lasting {
            color::YELLOW
        } else if shown.suggested || shown.picked {
            color::ACCENT
        } else {
            color::SEPARATOR
        };
        let number = button.number;
        // A label of two lines and one line below it fit where the button
        // is not low; an option's description has two lines of its own.
        let lines = if shown.detail.is_empty() || height == CHOICE {
            2
        } else {
            1
        };
        let part = match &button.press {
            Press::Option { ask, option } => Some(Said::Option(*ask, *option)),
            Press::Choice(key) => Some(Said::Choice(key.clone())),
            _ => None,
        };
        let said = part.map(|part| self.deck_said(part, &shown.label, lines, cx));
        let more_lines = if height > CHOICE { 2 } else { 1 };
        let rules = match &button.press {
            Press::Choice(key) if shown.lasting => {
                let part = Said::Grants(key.clone());
                Some(self.deck_said(part, &shown.detail, more_lines, cx))
            }
            _ => None,
        };
        div()
            .id(("answer-deck-choice", place))
            .debug_selector(move || format!("answer-deck-choice-{number}"))
            .role(Role::Button)
            .aria_label(shown.label.clone())
            .aria_selected(shown.picked)
            .relative()
            .flex_none()
            .w_full()
            .h(px(height))
            .overflow_hidden()
            .px(px(metric::SMALL_INSET))
            .flex()
            .items_center()
            .gap(px(metric::ROW_GAP))
            .rounded(px(radius::CONTROL))
            .bg(fill)
            .border_1()
            .border_color(rgb(edge))
            .children((number > 0).then(|| keycap(number, button.own, shown.picked)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .relative()
                            .text_points(text::NAME)
                            .when(height == CHOICE, |label| label.line_height(px(LABEL_LINE)))
                            .font_weight(weight::SEMIBOLD)
                            .line_clamp(lines)
                            .text_ellipsis()
                            .child(shown.label)
                            .children(said),
                    )
                    .children((!shown.detail.is_empty()).then(|| {
                        div()
                            .relative()
                            .text_points(text::SECONDARY)
                            .when(height == CHOICE, |detail| {
                                detail.line_height(px(LABEL_LINE))
                            })
                            .text_color(rgb(color::MUTED))
                            .line_clamp(more_lines)
                            .text_ellipsis()
                            .child(shown.detail)
                            .children(rules)
                    })),
            )
            .when(shown.suggested, |button| {
                button.child(
                    div()
                        .flex_none()
                        .text_points(text::SMALL)
                        .text_color(rgb(color::ACCENT))
                        .child(words::text("answer-deck-suggested")),
                )
            })
            .child(self.deck_tap(tap, cx))
            .children(choice_mark(place))
            .into_any_element()
    }

    /// Which question of a set the options belong to.
    fn deck_steps(&self, card: &Card, cx: &mut Context<Self>) -> AnyElement {
        let draft = self.shell.deck.deck.draft();
        let steps = card.question.asks.iter().enumerate().map(|(number, ask)| {
            let active = number == draft.active;
            let mark = if draft.answered(number) { "✓ " } else { "" };
            let name = if ask.header.is_empty() {
                (number + 1).to_string()
            } else {
                ask.header.clone()
            };
            div()
                .id(("answer-deck-step", number))
                .debug_selector(move || format!("answer-deck-step-{number}"))
                .role(Role::Tab)
                .aria_selected(active)
                .relative()
                .h_full()
                .min_w(px(metric::TOUCH))
                .px(px(metric::SMALL_INSET))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(radius::CONTROL))
                .when(active, |step| step.bg(Rgba::from(tint::SELECTED)))
                .child(div().truncate().child(format!("{mark}{name}")))
                .child(self.deck_tap(Tap::ShowAsk(number), cx))
        });
        div()
            .id("answer-deck-steps")
            .debug_selector(|| "answer-deck-steps".into())
            .flex_none()
            .h(px(STEPS))
            .flex()
            .overflow_hidden()
            .children(steps)
            .into_any_element()
    }

    /// The ways that are no choice of the agent.
    fn deck_actions(&self, item: &Item, cx: &mut Context<Self>) -> AnyElement {
        let deck = &self.shell.deck.deck;
        let live = deck
            .front()
            .is_some_and(|front| front.standing == Standing::Live);
        let drafted = deck.has_words();
        let reply = (live && deck.reply_target().is_some()).then(|| {
            let label = words::text(if drafted {
                "answer-deck-reply-kept"
            } else {
                "answer-deck-reply"
            });
            button("answer-deck-reply", label, Look::Quiet)
                .child(self.deck_tap(Tap::Reply, cx))
                .children(crate::qa_ax::mark(ids::DECK_REPLY, "Reply"))
        });
        let cancel = self.deck_cancel().filter(|_| live).map(|press| {
            let label = item
                .card()
                .map_or_else(String::new, |card| refusal(card, &press));
            let said = match &press {
                Press::Choice(key) => {
                    let part = Said::Choice(key.clone());
                    Some(self.deck_said(part, &label, LABEL_LINES, cx))
                }
                _ => None,
            };
            let id = "answer-deck-cancel";
            button_as(id.into(), id, label, Look::Quiet, said)
                .flex_shrink(1.)
                .min_w_0()
                .child(self.deck_tap(Tap::Press(press), cx))
                .children(crate::qa_ax::mark(ids::DECK_CANCEL, "Cancel"))
        });
        let question = matches!(item.content, Content::Question { .. });
        let dismiss = (!question).then(|| {
            button(
                "answer-deck-dismiss",
                words::text("answer-deck-dismiss"),
                Look::Quiet,
            )
            .child(self.deck_tap(Tap::Dismiss, cx))
            .children(crate::qa_ax::mark(ids::DECK_DISMISS, "Dismiss"))
        });
        let terminal = item.terminal().is_some().then(|| {
            let look = if question { Look::Quiet } else { Look::Main };
            button(
                "answer-deck-terminal",
                words::text("answer-deck-open-terminal"),
                look,
            )
            .child(self.deck_tap(Tap::Terminal, cx))
            .children(crate::qa_ax::mark(ids::DECK_TERMINAL, "Open terminal"))
        });
        let nowhere = (question && terminal.is_none()).then(|| {
            let attach = item.card().map_or("", |card| card.attach.as_str());
            let line = if attach.is_empty() {
                words::text("answer-deck-no-terminal")
            } else {
                words::with("answer-deck-attach", "command", attach)
            };
            div()
                .flex_1()
                .min_w_0()
                .line_clamp(2)
                .text_points(text::SECONDARY)
                .text_color(rgb(color::MUTED))
                .child(line)
        });
        div()
            .id("answer-deck-actions")
            .flex_none()
            .h(px(ACTIONS))
            .flex()
            .items_center()
            .gap(px(GAP))
            .children(reply)
            .children(cancel)
            .children(dismiss)
            .children(terminal)
            .children(nowhere)
            .into_any_element()
    }

    /// The text field with what it goes to and the button that sends it.
    fn deck_writing(
        &self,
        item: &Item,
        card: &Card,
        target: &Target,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // A question that ended while the owner wrote says so, in the place
        // of Send; the words stay.
        let front = self.shell.deck.deck.front();
        let ended = front.is_some_and(|front| front.standing != Standing::Live);
        let Some(visit) = &self.shell.deck.visit else {
            return div().into_any_element();
        };
        let goes_to = match target {
            Target::Ask(place) => card
                .question
                .asks
                .get(*place)
                .map(|ask| ask.question.clone())
                .unwrap_or_default(),
            Target::Choice(key) => card
                .choice(key)
                .map(|choice| choice.label.clone())
                .unwrap_or_default(),
        };
        let field = visit.field.clone();
        let hint = self.deck_hint();
        field.update(cx, |field, cx| {
            field.set_placeholder(words::text("answer-deck-text"), cx);
        });
        // Around the field every touch is claimed; the field itself takes
        // its own.
        let strip = |tap: AnyElement| {
            div()
                .relative()
                .flex()
                .items_center()
                .gap(px(GAP))
                .child(tap)
        };
        div()
            .flex()
            .flex_col()
            .gap(px(GAP))
            .p(px(PADDING))
            .child(
                strip(self.deck_tap(Tap::Nowhere, cx))
                    .h(px(metric::TOUCH))
                    .child(
                        div()
                            .id("answer-deck-target")
                            .debug_selector(|| "answer-deck-target".into())
                            .flex_1()
                            .min_w_0()
                            .line_clamp(2)
                            .text_color(rgb(color::ACCENT))
                            .child(goes_to),
                    )
                    .child(
                        button(
                            "answer-deck-leave-field",
                            words::text("answer-deck-leave-field"),
                            Look::Plain,
                        )
                        .child(self.deck_tap(Tap::LeaveField, cx))
                        .children(crate::qa_ax::mark(ids::DECK_LEAVE_FIELD, "Choices")),
                    ),
            )
            .child(field)
            .child(if ended {
                strip(self.deck_tap(Tap::Nowhere, cx)).child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(self.deck_confirm_row(item, cx)),
                )
            } else {
                strip(self.deck_tap(Tap::Nowhere, cx))
                    .h(px(metric::TOUCH + GAP))
                    .child(
                        button(
                            "answer-deck-send-text",
                            words::text("answer-deck-send-text"),
                            Look::Main,
                        )
                        .child(self.deck_tap(Tap::Press(Press::Text), cx))
                        .children(crate::qa_ax::mark(ids::DECK_SEND_TEXT, "Send text")),
                    )
                    .children(hint.map(|hint| {
                        div()
                            .id("answer-deck-hint")
                            .debug_selector(|| "answer-deck-hint".into())
                            .flex_1()
                            .min_w_0()
                            .text_color(rgb(color::YELLOW))
                            .child(hint)
                    }))
            })
            .into_any_element()
    }
}

fn column(width: f32) -> f32 {
    if width < COLUMN_FROM {
        NARROW_COLUMN
    } else {
        COLUMN
    }
}

fn column_width(frame: Frame) -> f32 {
    column(frame.width)
}

/// Which of `count` choices page `page` shows when `fit` rows fit: with more
/// than fit, one row turns the page.
fn page_of(count: usize, fit: usize, page: usize) -> (usize, usize) {
    if count <= fit {
        return (0, count);
    }
    let size = fit - 1;
    let pages = count.div_ceil(size);
    let from = page % pages * size;
    (from, (from + size).min(count))
}

fn keycap(number: u8, own: bool, picked: bool) -> Div {
    let label = if picked {
        "✓".to_owned()
    } else if number <= 9 {
        number.to_string()
    } else {
        String::new()
    };
    div()
        .flex_none()
        .size(px(KEYCAP))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(radius::BADGE))
        .text_points(text::SECONDARY)
        .map(|cap| {
            if own {
                cap.bg(rgb(color::SLATE)).text_color(rgb(color::TEXT))
            } else {
                cap.border_1()
                    .border_color(rgb(color::SLATE))
                    .text_color(rgb(color::MUTED))
            }
        })
        .child(label)
}

/// What the button says below the choice's own words.
fn detail(choice: &Choice, drafted: bool, unseen: usize) -> String {
    if choice.style == Style::Danger {
        return if choice.grants.is_empty() {
            words::text("answer-deck-lasting")
        } else {
            choice.grants.join("; ")
        };
    }
    if choice.approves() && unseen > 0 {
        return words::count("answer-deck-choice-unseen", unseen);
    }
    match choice.then {
        Then::Stops => words::text("answer-deck-stops"),
        _ if choice.text && !drafted => words::text("answer-deck-write"),
        _ => String::new(),
    }
}

/// The button that refuses a form. A refusal that lets the agent go on says
/// so in the helper's own words: it is the opposite of one that stops it.
fn refusal(card: &Card, press: &Press) -> String {
    let choice = match press {
        Press::Choice(key) => card.choice(key),
        _ => None,
    };
    match choice {
        Some(choice) if choice.then != Then::Stops => choice.label.clone(),
        _ => words::text("answer-deck-cancel"),
    }
}

/// What belongs beside the choices: what only the terminal says, what Yes
/// also allows, and where the call reaches. The terminal's warning comes
/// first: one line is always in sight.
pub(super) fn alerts(card: &Card) -> Vec<String> {
    let says = card
        .terminal_says
        .iter()
        .map(|line| words::with("answer-deck-terminal-says", "line", line));
    let grants = card
        .question
        .grants
        .iter()
        .map(|grant| words::with("answer-deck-also-allows", "grant", grant));
    let warnings = card.question.warnings.iter().map(|warning| match warning {
        Warning::OutsideProject(path) => words::with("answer-deck-outside", "path", path),
        Warning::OtherDirectory(path) => words::with("answer-deck-other-directory", "path", path),
        Warning::Other(code, path) => format!("{code}: {path}"),
    });
    says.chain(grants).chain(warnings).collect()
}

#[cfg(test)]
#[path = "decision_tests.rs"]
mod tests;
