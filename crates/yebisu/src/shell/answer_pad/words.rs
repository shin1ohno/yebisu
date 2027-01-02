//! The pad for a permission prompt of a known program: the answers as on the
//! cards, at the same places, and what they answer in a line above them.
use super::{
    PadKey,
    read::Question,
    view::{GAP, Pad, line},
};
use crate::{
    app::Smoke,
    core::ask::Facts,
    settings_pages::fonts::TERMINAL_FAMILY,
    shell::{
        attention::{
            facts::{COMMAND, mark},
            verbs::{self, END, LEAST},
        },
        design::{Design, Labels, QuestionForm},
        measure::{self, Face},
        style::{color, metric, text, weight},
        text_size::TextPoints as _,
    },
};
use gpui::{
    Context, Div, ParentElement as _, Styled as _, div, prelude::FluentBuilder as _, px, rgb,
};

/// The line height of the facts, as a part of their size.
const LINE: f32 = 1.4;
/// A longer command stays in the terminal, which has it all.
const ROWS: usize = 2;

/// Verb, mark and command over the answers, and their height. A command that
/// does not fit whole stands in the terminal right above: then the mark is
/// alone. `None` when there is nothing to say.
pub(super) fn facts(question: &Question, design: &Design, width: f32) -> Option<(f32, Div)> {
    let risk = question.risk.filter(|_| design.risk_mark);
    let facts = question.facts.as_ref();
    let facts = facts.filter(|_| design.question_form == QuestionForm::Facts);
    let verb = facts.map(|facts| match &facts.place {
        Some(folder) => format!("{} in {folder}", facts.verb),
        None => facts.verb.to_owned(),
    });
    let plain = Face::Words(weight::REGULAR);
    let taken =
        |words: &str, size: f32, face: Face| measure::width(words, size, face) + metric::INLINE_GAP;
    let bold = Face::Words(weight::BOLD);
    let mark_width = risk.map_or(0., |risk| {
        taken(risk.words(), text::SMALL, bold) + 2. * metric::TIGHT_GAP
    });
    let verb_width = verb
        .as_ref()
        .map_or(0., |verb| taken(verb, text::BASE, plain));
    let room = width - mark_width - verb_width;
    let size = design.subject_size;
    let fits = |facts: &&Facts| {
        let rows = facts.subject.iter();
        let rows = rows.map(|row| measure::rows(row, size, COMMAND, room));
        room >= width / 3. && rows.sum::<usize>() <= ROWS
    };
    let subject = facts.filter(fits).map(|facts| {
        div()
            .flex_1()
            .min_w_0()
            .font_family(TERMINAL_FAMILY)
            .text_points(size)
            .font_weight(weight::SEMIBOLD)
            .line_height(px(size * LINE))
            .children(facts.subject.iter().map(|row| div().child(row.clone())))
    });
    if subject.is_none() && risk.is_none() {
        return None;
    }
    // The same height for one row and for two: nothing below it moves.
    let height = match subject {
        Some(_) => ROWS as f32 * size * LINE + GAP,
        None => MARK_LINE,
    };
    let verb = verb.filter(|_| subject.is_some() || verb_width + mark_width <= width);
    let words = line(height)
        .items_center()
        .gap(px(metric::INLINE_GAP))
        .pb(px(GAP))
        .children(risk.map(mark))
        .children(verb.map(|verb| {
            div()
                .flex_none()
                .text_points(text::BASE)
                .text_color(rgb(color::MUTED))
                .child(verb)
        }))
        .children(subject);
    Some((height, words))
}

/// The height of the mark on a line of its own.
pub(super) const MARK_LINE: f32 = 24.;

impl Pad<'_> {
    /// The answers with short words, the first and the last at their places
    /// and the others between them, below each other when they need it.
    pub(super) fn verbs(&self, width: f32, cx: &Context<Smoke>) -> Option<(f32, Div)> {
        let choices = &self.shown.question.choices;
        let last = choices.len().checked_sub(1)?;
        let end = width * END;
        let middle = width - 2. * (end + GAP);
        let between = last.saturating_sub(1);
        let gaps = between.saturating_sub(1) as f32 * GAP;
        let each = (middle - gaps) / between.max(1) as f32;
        let all = verbs::words(choices, Labels::Verb);
        let beside = verbs::beside(&all[1.min(last)..last], each);
        let each = if beside { each } else { middle };
        let one = self.height.max(LEAST);
        let height = match beside {
            true => one,
            false => between as f32 * one + gaps,
        };
        let ink = if self.live {
            color::MUTED
        } else {
            color::DISABLED
        };
        let button = |(index, choice): (usize, &crate::core::ask::Choice)| {
            let name = format!("pad-answer-{}", choice.key);
            let ink = match self.sent == Some(name.as_str()) {
                true => color::BACKGROUND,
                false => ink,
            };
            let label = format!("Answer {}: {}", choice.key, choice.label);
            let key = PadKey::Type(choice.key.clone());
            let (width, height) = match index == 0 || index == last {
                true => (end, height),
                false => (each, one),
            };
            self.button(name, label, key, height, cx)
                .flex_none()
                .w(px(width))
                .px(px(metric::INLINE_GAP))
                .child(verbs::stacked(all[index].clone(), ink))
        };
        // Two answers alone keep the distance they have with more.
        let between = choices.iter().enumerate().take(last).skip(1).map(button);
        let between = div()
            .flex()
            .flex_none()
            .w(px(middle))
            .gap(px(GAP))
            .when(!beside, |between| between.flex_col())
            .children(between.collect::<Vec<_>>());
        let row = line(height).child(button((0, choices.first()?)));
        let deny = (last > 0).then(|| button((last, &choices[last])));
        Some((height, row.child(between).children(deny)))
    }
}
