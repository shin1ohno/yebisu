//! The buttons of a card: every answer its terminal offers, and what stands
//! in their place when there is none, too little room or an answer to undo.
use super::{
    CardOf, Phase, Waiting, facts,
    fitting::{Below, Hidden, Look},
    label, verbs,
    view::{control, question, whole},
};
use crate::{
    app::Smoke,
    core::ask::{Ask, Choice, Shown, names_a_tool},
    shell::{
        design::{self, Card, Design, Labels, QuestionForm},
        measure::{self, Face},
        style::{color, metric, radius, text, tint, weight},
        text_size::TextPoints as _,
    },
};
use gpui::{
    AnyElement, Context, Div, Hsla, InteractiveElement as _, IntoElement as _, ParentElement as _,
    Role, Stateful, StatefulInteractiveElement as _, Styled as _, div, prelude::FluentBuilder as _,
    px, rgb,
};
use std::time::{Duration, Instant};

use crate::measure::places::{DOCK_ANSWER, DOCK_MORE, DOCK_REPLY};

/// The most rows of text on a button beside others; longer words go below
/// each other.
const BUTTON_ROWS: usize = 3;
/// On a card whose terminal does not show all of its question.
const PARTIAL: &str = "This may not be all of it";
/// On a docked card whose question and answers have no room beside each other.
const NO_ROOM: &str = "No room here for all of it";
/// The least room a one-line card leaves its name and subject.
const WORDS: f32 = 96.;
/// The least width of a button beside others.
pub(super) const BUTTON: f32 = 56.;
/// The key and its gap before a button's words.
const KEY: f32 = 14.;

/// The buttons a one-line card has room for.
#[derive(Clone, Copy, PartialEq)]
enum Inline {
    All,
    /// Yes and no; the rest on demand.
    Ends,
    None,
}

/// Which buttons fit, and the points they leave for the words.
fn inline(
    choices: &[Choice],
    labels: &[String],
    (room, size, least): (f32, f32, f32),
) -> (Inline, f32) {
    let needed = |index: usize| {
        let around = 2. * (metric::INLINE_GAP + metric::LINE);
        let words = label::width(&labels[index], size) + around;
        words.max(least) + metric::TIGHT_GAP
    };
    let room = room - WORDS;
    let all = (0..labels.len()).map(needed).sum::<f32>();
    let ends = needed(0) + needed(labels.len() - 1) + metric::TOUCH + metric::TIGHT_GAP;
    // One line has no room to say for what an answer is that lasts.
    let verb = |(choice, words): (&Choice, &String)| {
        let short = choice.short().filter(|short| !short.scope.is_empty());
        short.is_some_and(|short| words.starts_with(short.word))
    };
    let bounded = label::yes_to_no(choices) && choices.iter().zip(labels).any(verb);
    if all <= room && !bounded {
        (Inline::All, room + WORDS - all)
    } else if label::yes_to_no(choices) && ends <= room {
        (Inline::Ends, room + WORDS - ends)
    } else {
        (Inline::None, 0.)
    }
}

/// The question in the two rows a dense card has for it, and whether part of
/// it is missing there. Where its terminal may have broken a row, a line does
/// not tell what the command is: its rows do. What an answer means in the
/// words under it has no room there either.
pub(super) fn dense(to: &Waiting, size: f32, room: f32) -> (String, bool) {
    let facts = facts::of(to);
    let told = |ask: &Ask| ask.choices.iter().any(|choice| !choice.detail.is_empty());
    let less =
        facts.as_ref().is_some_and(|facts| facts.broken) || to.ask.as_ref().is_some_and(told);
    let shown = match facts {
        Some(facts) => Shown {
            lines: facts::told(&facts),
            ..Shown::default()
        },
        None => whole(to),
    };
    let title = shown.lines.len() > 1 && names_a_tool(&shown.lines[0]);
    let lines = &shown.lines[usize::from(title)..];
    let fits = |words: &String| {
        let rows = |weight| measure::rows(words, size, Face::Words(weight), room);
        rows(weight::REGULAR).max(rows(weight::MEDIUM)) <= 2
    };
    let all = lines.join(" · ");
    if fits(&all) {
        return (all, less || shown.is_cut());
    }
    let fewer = (1..lines.len())
        .rev()
        .map(|count| lines[..count].join(" · "));
    let most = fewer.into_iter().find(fits);
    (most.unwrap_or_else(|| lines[0].clone()), true)
}

/// Whether all of a question is in its terminal alone. One that wants words
/// can be read here as far as it goes before its terminal is opened.
fn goes_on_elsewhere(to: &Waiting, expanded: bool) -> bool {
    let partial =
        |ask: &Ask| ask.hidden || ask.is_partial() && (expanded || !ask.choices.is_empty());
    to.ask.as_ref().is_some_and(partial)
}

/// Whether the card leaves out lines of its question by itself, in `room`
/// points.
pub(super) fn left_out(to: &Waiting, design: &Design, room: f32, expanded: bool) -> bool {
    let full = expanded || design.card == Card::Full;
    match facts::Form::of(to, design, room, expanded) {
        Some(form) if full => form.shown().is_cut(),
        None if expanded => whole(to).is_cut(),
        None if full => question(to, design.question_lines).is_cut(),
        _ => dense(to, design.question_size, room).1,
    }
}

impl Smoke {
    /// What the card says of a question that it does not show whole: that the
    /// rest is elsewhere, or "3 more lines" and the tap that shows them.
    pub(super) fn rest(
        &self,
        card: &CardOf,
        shown: &Shown,
        look: Look,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let why = match look.below {
            _ if goes_on_elsewhere(&card.to, look.expanded) => Some(PARTIAL),
            Below::Terminal => Some(NO_ROOM),
            _ => None,
        };
        if let Some(why) = why.filter(|_| design::current().answer_on_card) {
            let note = div()
                .debug_selector(|| "attention-partial".into())
                .text_points(text::SECONDARY)
                .text_color(rgb(color::YELLOW))
                .child(why);
            return Some(note.into_any_element());
        }
        self.more(card, shown, look, cx)
            .map(Stateful::into_any_element)
    }

    fn more(
        &self,
        card: &CardOf,
        shown: &Shown,
        look: Look,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let words = match (shown.left, shown.above) {
            (0, false) => return None,
            (0, true) => "more above".to_owned(),
            (1, _) => "1 more line".to_owned(),
            (left, _) => format!("{left} more lines"),
        };
        let design = design::current();
        // One way to all of it is enough where the answers wait for it.
        let ask = card.to.ask.as_ref();
        let answers = ask.is_some_and(|ask| !ask.choices.is_empty())
            && design.answer_on_card
            && !design.cut_answers;
        if look.expanded || answers {
            return None;
        }
        Some(self.more_button(card, words, cx))
    }

    fn more_button(&self, card: &CardOf, words: String, cx: &mut Context<Self>) -> Stateful<Div> {
        let id = card.id().clone();
        let name = format!("attention-more-{}", control(&id));
        let selector = name.clone();
        div()
            .id(gpui::ElementId::Name(name.into()))
            .debug_selector(move || selector.clone())
            .role(Role::Button)
            .aria_label(format!("Show all of {}: {words}", card.title()))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .min_w(px(metric::TOUCH))
            .h(px(metric::TOUCH))
            .px(px(metric::INLINE_GAP))
            .text_points(text::SECONDARY)
            .text_color(rgb(color::ACCENT))
            .child(words)
            .relative()
            .children(design::current().dead_edges(metric::TOUCH))
            .children(crate::measure::of_agent(DOCK_MORE, card.id()))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.shell.attention.finger_up();
                this.shell.attention.expanded.insert(id.clone());
                if design::current().inbox == design::Inbox::Dock {
                    // All of it needs the room of the keyboard.
                    window.dismiss_virtual_keyboard();
                }
                cx.notify();
            }))
    }

    /// The answers of a one-line card, and the points they leave its words.
    pub(super) fn inline_answers(
        &self,
        card: &CardOf,
        design: &Design,
        (room, look): (f32, Look),
        cx: &mut Context<Self>,
    ) -> (f32, Vec<AnyElement>) {
        let choices = card.to.ask.as_ref().map(|ask| ask.choices.as_slice());
        let choices = choices.unwrap_or_default();
        if !design.answer_on_card {
            return (room, Vec::new());
        }
        // Why an answer did not arrive stands where the question would.
        let covered = card.refused.is_some() || look.below != Below::Answers;
        let beside = room - 2. * metric::TOUCH;
        if choices.is_empty() {
            let reply = self.reply(card, design, "Open", cx);
            return (beside, vec![reply.into_any_element()]);
        }
        if let Phase::Held(key) = &card.phase {
            let undo = self.undo(card, key, design, cx).max_w(px(room - WORDS));
            return (WORDS, vec![undo.into_any_element()]);
        }
        // Over the keyboard the line is all there is: its answers are wider.
        let least = match design.question_form {
            QuestionForm::Whole => metric::TOUCH,
            QuestionForm::Facts => 1.5 * metric::TOUCH,
        };
        let labels = match design.labels {
            Labels::Verb if verbs::known(&card.to) => label::verbs(choices),
            _ => label::labels(choices, true),
        };
        let buttons = |indexes: &[usize], cx: &mut Context<Self>| -> Vec<AnyElement> {
            indexes
                .iter()
                .map(|index| {
                    let words = labels[*index].as_str();
                    let button = self.answer(card, (*index, words), (design, look), cx);
                    button
                        .flex_none()
                        .justify_center()
                        .min_w(px(least))
                        .into_any_element()
                })
                .collect()
        };
        let all: Vec<usize> = (0..choices.len()).collect();
        let (fits, words) = inline(choices, &labels, (room, facts::button(design), least));
        let cut = covered || dense(&card.to, facts::small(design), words).1;
        match if cut && !design.cut_answers {
            Inline::None
        } else {
            fits
        } {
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
                    .h(px(super::inbox::line_height(design)))
                    .rounded(px(radius::CONTROL))
                    .bg(Hsla::from(tint::SELECTED));
                (beside, vec![more.into_any_element()])
            }
        }
    }

    /// The buttons under a question: beside each other while their words
    /// fit, else below each other. An answered card keeps its height.
    pub(super) fn answers(
        &self,
        card: &CardOf,
        design: &Design,
        space: (f32, Look),
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        // A finger that misses an answer by a little opens nothing instead.
        let around = div()
            .id("attention-beside")
            .w_full()
            .flex_none()
            .pb(px(metric::ROW_GAP))
            .mb(px(-metric::ROW_GAP))
            .on_click(|_, _, cx| cx.stop_propagation());
        let row = self.answer_row(card, design, space, cx)?;
        Some(around.child(row).into_any_element())
    }

    pub(super) fn answer_row(
        &self,
        card: &CardOf,
        design: &Design,
        (room, look): (f32, Look),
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
        let expanded = look.expanded;
        let cut = left_out(&card.to, design, room, expanded);
        if design.cut_answers {
            // Only to measure what it costs.
        } else if whole(&card.to).is_cut() || expanded && cut || look.below == Below::Terminal {
            // Its terminal alone has all of it, or room for it.
            let reply = self.reply(card, design, "Open to reply", cx);
            return Some(reply.w_full().into_any_element());
        } else if let Below::Turn(height) = look.below {
            let hidden = look.hidden.unwrap_or_default();
            return Some(self.turn(card, design, (room, height, hidden), cx));
        } else if cut || look.below == Below::Rest {
            let all = self.more_button(card, "Show all to answer".into(), cx);
            let fill = Hsla::from(tint::SELECTED);
            return Some(
                all.w_full()
                    .rounded(px(radius::CONTROL))
                    .bg(fill)
                    .into_any_element(),
            );
        }
        let undo = match &card.phase {
            Phase::Held(key) => Some(self.undo(card, key, design, cx).absolute().inset_0()),
            _ => None,
        };
        if card.is_shared() {
            let row = self.shared_answers(card, design, room, cx)?;
            return Some(row.children(undo).into_any_element());
        }
        if verbs::placed(design) && verbs::known(&card.to) {
            let row = self.verb_answers(card, choices, design, room, cx);
            return Some(row.children(undo).into_any_element());
        }
        let labels = label::labels(choices, design.labels != Labels::Whole && !expanded);
        let gaps = metric::TIGHT_GAP * (choices.len() - 1) as f32;
        let around = |(choice, words): (&Choice, &String)| {
            let key = match design.question_form {
                QuestionForm::Whole => label::key(choice).map_or(0., |_| KEY),
                QuestionForm::Facts => 0.,
            };
            (
                words.clone(),
                2. * (metric::INLINE_GAP + metric::LINE) + key,
            )
        };
        let words: Vec<_> = choices.iter().zip(&labels).map(around).collect();
        let described = choices.iter().any(|choice| !choice.detail.is_empty());
        let full = look.expanded || design.card == Card::Full;
        let beside = !design.stacked_buttons && !(described && full);
        let widths = beside
            .then(|| {
                let room = (room - gaps, BUTTON_ROWS);
                label::widths(&words, facts::button(design), room, design.first_wider)
            })
            .flatten();
        // Many short answers go in pairs before each gets a line of its own.
        let half = (room - metric::TIGHT_GAP) / 2.;
        let pairs = beside
            && choices.len() > 3
            && words.iter().all(|(words, around)| {
                label::rows(words, facts::button(design), half - around) <= 2
            });
        let stacked = widths.is_none() && !pairs;
        let buttons = (0..choices.len()).map(|index| {
            let button = self.answer(card, (index, &labels[index]), (design, look), cx);
            match &widths {
                Some(widths) => button.w(px(widths[index])).justify_center(),
                None if pairs => button.w(px(half)),
                None => button
                    .w_full()
                    .when(design.first_wider && index == 0, |button| {
                        button.min_h(px(design.button_height * 1.3))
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
            .when(pairs && widths.is_none(), |row| row.flex_wrap())
            .children(buttons);
        Some(row.children(undo).into_any_element())
    }

    /// The way to the rest of a question that is longer than the dock, in the
    /// room its answers will have. It stands where the last one will, which
    /// refuses: a tap too many on it allows nothing.
    fn turn(
        &self,
        card: &CardOf,
        design: &Design,
        (room, height, hidden): (f32, f32, Hidden),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let words = match (hidden.below / facts::row(&card.to, design)).ceil() as usize {
            0 | 1 => "1 more line".to_owned(),
            lines => format!("{lines} more lines"),
        };
        let name = format!("attention-turn-{}", control(card.id()));
        let selector = name.clone();
        let button = div()
            .id(gpui::ElementId::Name(name.into()))
            .debug_selector(move || selector.clone())
            .role(Role::Button)
            .aria_label(format!("Read on: {words}"))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w(px(room / 2.))
            .h(px(design.button_height))
            .rounded(px(radius::CONTROL))
            .bg(Hsla::from(tint::SELECTED))
            .text_points(facts::button(design))
            .text_color(rgb(color::ACCENT))
            .child(words)
            .children(crate::measure::of_agent(DOCK_MORE, card.id()))
            .on_click(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.shell.attention.finger_up();
                this.shell.attention.reading.turn();
                cx.notify();
            }));
        let why = div()
            .flex_1()
            .min_w_0()
            .text_points(text::SECONDARY)
            .text_color(rgb(color::MUTED))
            .child("The answers come at its end");
        let row = div()
            .flex()
            .items_end()
            .w_full()
            .gap(px(metric::INLINE_GAP));
        let row = row.h(px(height.max(design.button_height)));
        row.child(why).child(button).into_any_element()
    }

    fn answer(
        &self,
        card: &CardOf,
        (index, words): (usize, &str),
        (design, look): (&Design, Look),
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let choice = &card.choices()[index];
        let (button, lit) = self.answer_button(card, choice, design, cx);
        // A finger needs no key; its number is one word more to read.
        let numbered = design.question_form == QuestionForm::Whole
            && (design.card != Card::OneLine || look.expanded);
        button
            .children(label::key(choice).filter(|_| numbered).map(|key| {
                div()
                    .flex_none()
                    .min_w(px(KEY - metric::TIGHT_GAP))
                    .text_points(text::SMALL)
                    .text_color(rgb(match lit {
                        true => color::MUTED,
                        false => color::DISABLED,
                    }))
                    .child(key.to_owned())
            }))
            .child(div().min_w_0().child(words.to_owned()).when(
                !choice.detail.is_empty() && (look.expanded || design.card == Card::Full),
                |words| {
                    words.child(
                        div()
                            .text_points(facts::small(design))
                            .font_weight(weight::REGULAR)
                            .text_color(rgb(color::MUTED))
                            .child(choice.detail.clone()),
                    )
                },
            ))
    }

    /// The button of an answer without its words, and whether it takes a tap
    /// or was the one tapped.
    pub(super) fn answer_button(
        &self,
        card: &CardOf,
        choice: &Choice,
        design: &Design,
        cx: &mut Context<Self>,
    ) -> (Stateful<Div>, bool) {
        let name = format!("attention-answer-{}-{}", control(card.id()), choice.key);
        let selector = name.clone();
        let guard = Duration::from_millis(design.guard_ms);
        let attention = &self.shell.attention;
        let ready = card.phase == Phase::Open
            && attention.stands(card.id(), guard, Instant::now())
            && !attention.reads_on(card.id());
        let chosen = card.phase == Phase::Answered(choice.key.clone());
        let ink = if ready || chosen {
            color::TEXT
        } else {
            color::DISABLED
        };
        let (answered, pressed) = (card.clone(), choice.key.clone());
        let button = div()
            .id(gpui::ElementId::Name(name.into()))
            .debug_selector(move || selector.clone())
            .role(Role::Button)
            .aria_label(format!("Answer {}: {}", card.title(), choice.label))
            .flex()
            .items_center()
            .gap(px(metric::TIGHT_GAP))
            .min_w_0()
            .min_h(px(design.button_height))
            .px(px(metric::INLINE_GAP))
            .rounded(px(radius::CONTROL))
            .border_1()
            .text_points(facts::button(design))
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
            .py(px(metric::SEGMENT_INSET))
            .relative()
            .children(design.dead_edges(design.button_height))
            .children(crate::measure::of_agent(DOCK_ANSWER, card.id()))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                match answered.is_shared() {
                    true => this.answer_together(&answered, &pressed, cx),
                    false => this.answer_waiting(&answered.to, &pressed, cx),
                }
            }));
        (button, ready || chosen)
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
            .h(px(design.button_height))
            .px(px(metric::INSET))
            .rounded(px(radius::CONTROL))
            .bg(Hsla::from(tint::SELECTED))
            .text_points(text::BASE)
            .font_weight(weight::MEDIUM)
            .child(words)
            .children(crate::measure::of_agent(DOCK_REPLY, card.id()))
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
        let words = chosen.map(|choice| choice.label.replace('\n', " ")).next();
        let words = words.unwrap_or_default();
        let all: Vec<_> = card.all().map(|to| to.line.row.identity.clone()).collect();
        div()
            .id(gpui::ElementId::Name(name.into()))
            .debug_selector(move || selector.clone())
            .role(Role::Button)
            .aria_label(format!("Undo {words} for {}", card.title()))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(metric::INLINE_GAP))
            .min_h(px(design.button_height))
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
                for id in &all {
                    this.shell.attention.undo(id);
                }
                cx.notify();
            }))
    }
}
