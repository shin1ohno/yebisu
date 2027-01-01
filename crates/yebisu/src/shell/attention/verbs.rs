//! The answers of permission prompts at places of their own: "Allow" first,
//! "Deny" last, whatever else is offered between them or, on a narrow card,
//! above them. The hand learns two places and never has to look for them.
//! The pad under a terminal has them at the same shares of its width.
use super::{CardOf, Waiting, label};
use crate::{
    app::Smoke,
    core::ask::Choice,
    shell::{
        design::{Design, Labels, QuestionForm},
        style::{color, metric, text, weight},
        text_size::TextPoints as _,
    },
};
use gpui::{
    Context, Div, ParentElement as _, Stateful, Styled as _, div, prelude::FluentBuilder as _, px,
    rgb,
};

/// From this width on all answers stand in one row.
pub(super) const WIDE: f32 = 420.;
/// The part of it that is for the first and for the last answer each.
pub(in crate::shell) const END: f32 = 0.22;
/// The most rows of a scope on a button beside another one.
const SCOPE_ROWS: usize = 2;

/// The line of a word, and between an answer for once and one that lasts:
/// a finger that misses the one must not land on the other.
const WORD_LINE: f32 = 18.;
pub(super) const APART: f32 = metric::GAP;

/// The word on an answer's button, and what the word leaves out.
pub(in crate::shell) type Words = (String, String);

/// Every answer in the words of the design.
pub(in crate::shell) fn words(choices: &[Choice], labels: Labels) -> Vec<Words> {
    let whole = label::labels(choices, labels != Labels::Whole);
    let of = |(choice, whole): (&Choice, String)| {
        let short = choice.short().filter(|_| labels == Labels::Verb);
        short.map_or((whole, String::new()), |short| {
            (short.word.to_owned(), short.scope)
        })
    };
    choices.iter().zip(whole).map(of).collect()
}

/// Whether these words fit a button `width` points wide. Words without a scope
/// may take `rows`.
fn fits((word, scope): &Words, width: f32, rows: usize) -> bool {
    let room = width - 2. * (metric::INLINE_GAP + metric::LINE);
    let needs = |text: &str, size: f32| label::rows(text, size, room);
    match scope.is_empty() {
        true => needs(word, text::SHEET_TITLE) <= rows,
        false => needs(word, text::SHEET_TITLE) <= 1 && needs(scope, text::SECONDARY) <= SCOPE_ROWS,
    }
}

/// Whether these words fit buttons `room` points wide.
pub(in crate::shell) fn beside(all: &[Words], room: f32) -> bool {
    all.iter().all(|words| fits(words, room, SCOPE_ROWS))
}

/// The widths of buttons beside each other in `room` points: what each needs
/// for `rows` of words, and the same share of the rest. `None` when they do
/// not fit.
fn shares(all: &[Words], room: f32, rows: usize) -> Option<Vec<f32>> {
    const STEP: f32 = 4.;
    let most = room - metric::TIGHT_GAP * all.len().saturating_sub(1) as f32;
    let needed = |words: &Words| {
        let widths = (0..).map(|step| super::buttons::BUTTON + STEP * step as f32);
        let mut widths = widths.take_while(|width| *width <= most);
        widths.find(|width| fits(words, *width, rows))
    };
    let widths: Vec<f32> = all.iter().map(needed).collect::<Option<_>>()?;
    let rest = most - widths.iter().sum::<f32>();
    let share = rest / widths.len().max(1) as f32;
    (rest >= 0.).then(|| widths.iter().map(|width| width + share).collect())
}

/// A word with its scope below it, as every button of an answer shows them.
pub(in crate::shell) fn stacked((word, scope): Words, ink: u32) -> Div {
    let scope = (!scope.is_empty()).then(|| {
        div()
            .w_full()
            .text_points(text::SECONDARY)
            .line_height(px(text::AGENT_LINE))
            .font_weight(weight::REGULAR)
            .text_color(rgb(ink))
            .child(scope)
    });
    div()
        .min_w_0()
        .text_center()
        .line_height(px(WORD_LINE))
        .child(div().text_points(text::SHEET_TITLE).child(word))
        .children(scope)
}

/// The room these buttons need for a word and the usual rows of its scope,
/// so that every question has them at the same place.
pub(super) fn height(design: &Design) -> f32 {
    let rows = word_rows(design.labels) as f32;
    let whole = rows * WORD_LINE + 2. * (2. * metric::SEGMENT_INSET + metric::LINE);
    design.button_height.max(LEAST).max(whole)
}

/// The room for the answers of most questions: two that last below each other,
/// between the first and the last one or, on a narrow card, above them.
pub(super) fn room(design: &Design, wide: bool) -> f32 {
    let two = 2. * height(design) + metric::TIGHT_GAP;
    match wide {
        true => two,
        false => two + APART + height(design),
    }
}

/// The most rows of an answer without a scope: as the terminal writes it, an
/// answer is a sentence.
fn word_rows(labels: Labels) -> usize {
    match labels {
        Labels::Verb => SCOPE_ROWS,
        Labels::Whole | Labels::Clause => 3,
    }
}

/// A word and two rows below it, with the frame.
pub(in crate::shell) const LEAST: f32 =
    WORD_LINE + SCOPE_ROWS as f32 * text::AGENT_LINE + 2. * (metric::SEGMENT_INSET + metric::LINE);

/// Whether this is a prompt whose answers have words of their own.
pub(super) fn known(to: &Waiting) -> bool {
    to.ask.as_ref().is_some_and(|ask| ask.facts().is_some())
}

/// Whether the answers of known prompts have places of their own.
pub(super) fn placed(design: &Design) -> bool {
    design.labels == Labels::Verb || design.question_form == QuestionForm::Facts
}

impl Smoke {
    /// A button with its short word and, below it, what the word leaves out.
    fn verb(
        &self,
        card: &CardOf,
        (index, words): (usize, &Words),
        design: &Design,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let choice = &card.choices()[index];
        let (button, lit) = self.answer_button(card, choice, design, cx);
        let ink = if lit { color::MUTED } else { color::DISABLED };
        button
            .min_h(px(height(design)))
            .justify_center()
            .child(stacked(words.clone(), ink))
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
        let all = words(choices, design.labels);
        let wide = room >= WIDE;
        let end = if wide {
            room * END
        } else {
            (room - APART) / 2.
        };
        let middle = if wide {
            room - 2. * (end + APART)
        } else {
            room
        };
        let between = &all[1.min(last)..last];
        let beside = shares(between, middle, word_rows(design.labels));
        let others = between.iter().enumerate().map(|(index, words)| {
            let button = self.verb(card, (index + 1, words), design, cx);
            match &beside {
                Some(widths) => button.w(px(widths[index])),
                None => button.w_full(),
            }
        });
        let others = div()
            .flex()
            .w(px(middle))
            .gap(px(gap))
            .when(beside.is_none(), |others| others.flex_col())
            .children(others.collect::<Vec<_>>());
        let first = self.verb(card, (0, &all[0]), design, cx).w(px(end));
        let deny = self.verb(card, (last, &all[last]), design, cx).w(px(end));
        let row = div().relative().flex().w_full().gap(px(APART));
        if wide {
            // However much stands between them, these two stay where they are.
            return row.items_end().child(first).child(others).child(deny);
        }
        row.flex_col()
            .when(last > 1, |rows| rows.child(others))
            .child(
                div()
                    .flex()
                    .w_full()
                    .gap(px(APART))
                    .child(first)
                    .child(deny),
            )
    }
}
