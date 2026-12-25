//! The answers of permission prompts at places of their own: "Allow" first,
//! "Deny" last, whatever else is offered between them or, on a narrow card,
//! above them. The hand learns two places and never has to look for them.
//! The pad under a terminal has them at the same shares of its width.
use super::{CardOf, Waiting, label};
use crate::{
    app::Smoke,
    core::ask::Choice,
    shell::{
        design::Design,
        style::{color, metric, text, weight},
        text_size::TextPoints as _,
    },
};
use gpui::{
    Context, Div, ParentElement as _, Stateful, Styled as _, div, prelude::FluentBuilder as _, px,
    rgb,
};

/// From this width on all answers stand in one row.
const WIDE: f32 = 420.;
/// The part of it that is for the first and for the last answer each.
pub(in crate::shell) const END: f32 = 0.22;
/// The most rows of a scope on a button beside another one.
const SCOPE_ROWS: usize = 2;

/// The word on an answer's button, and what the word leaves out.
pub(in crate::shell) fn words(choice: &Choice) -> (String, String) {
    match choice.short() {
        Some(short) => (short.word.to_owned(), short.scope),
        None => (choice.label.clone(), String::new()),
    }
}

/// Whether the scopes of `choices` fit buttons `room` points wide.
pub(in crate::shell) fn beside<'a>(
    choices: impl IntoIterator<Item = &'a Choice>,
    room: f32,
) -> bool {
    let around = 2. * (metric::INLINE_GAP + metric::LINE);
    choices.into_iter().all(|choice| {
        let (word, scope) = words(choice);
        let rows = |text: &str, size: f32| label::rows(text, size, room - around);
        rows(&word, text::NAME) <= 1
            && (scope.is_empty() || rows(&scope, text::SECONDARY) <= SCOPE_ROWS)
    })
}

/// A word with its scope below it, as every button of an answer shows them.
pub(in crate::shell) fn stacked(word: String, scope: String, ink: u32) -> Div {
    let scope = (!scope.is_empty()).then(|| {
        div()
            .w_full()
            .text_points(text::SECONDARY)
            .font_weight(weight::REGULAR)
            .text_color(rgb(ink))
            .child(scope)
    });
    div()
        .min_w_0()
        .text_center()
        .line_height(px(text::AGENT_LINE))
        .child(div().text_points(text::NAME).child(word))
        .children(scope)
}

/// The room these buttons need for a word and the usual rows of its scope,
/// so that every question has them at the same place.
pub(super) fn height(design: &Design) -> f32 {
    design.button_height.max(LEAST)
}

/// A word and two rows below it, with the frame.
pub(in crate::shell) const LEAST: f32 =
    (1. + SCOPE_ROWS as f32) * text::AGENT_LINE + 2. * (metric::SEGMENT_INSET + metric::LINE);

/// Whether this is a prompt whose answers have words of their own.
pub(super) fn known(to: &Waiting) -> bool {
    to.ask.as_ref().is_some_and(|ask| ask.facts().is_some())
}

impl Smoke {
    /// A button with its short word and, below it, what the word leaves out.
    fn verb(
        &self,
        card: &CardOf,
        choice: (usize, &Choice),
        design: &Design,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (button, lit) = self.answer_button(card, choice.0, design, cx);
        let (word, scope) = words(choice.1);
        let ink = if lit { color::MUTED } else { color::DISABLED };
        button
            .min_h(px(height(design)))
            .justify_center()
            .child(stacked(word, scope, ink))
    }

    pub(super) fn verb_answers(
        &self,
        card: &CardOf,
        choices: &[Choice],
        design: &Design,
        room: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let last = choices.len() - 1;
        let gap = metric::TIGHT_GAP;
        let wide = room >= WIDE;
        let end = if wide { room * END } else { (room - gap) / 2. };
        let middle = if wide { room - 2. * (end + gap) } else { room };
        let between: Vec<_> = choices.iter().enumerate().take(last).skip(1).collect();
        let each =
            (middle - gap * between.len().saturating_sub(1) as f32) / between.len().max(1) as f32;
        let beside = beside(between.iter().map(|(_, choice)| *choice), each);
        let others = between.into_iter().map(|choice| {
            let button = self.verb(card, choice, design, cx);
            if beside {
                button.w(px(each))
            } else {
                button.w_full()
            }
        });
        let others = div()
            .flex()
            .w(px(middle))
            .gap(px(gap))
            .when(!beside, |others| others.flex_col())
            .children(others.collect::<Vec<_>>());
        let first = self.verb(card, (0, &choices[0]), design, cx).w(px(end));
        let deny = self
            .verb(card, (last, &choices[last]), design, cx)
            .w(px(end));
        let row = div().relative().flex().w_full().gap(px(gap));
        if wide {
            return row.child(first).child(others).child(deny);
        }
        row.flex_col()
            .when(last > 1, |rows| rows.child(others))
            .child(div().flex().w_full().gap(px(gap)).child(first).child(deny))
    }
}
