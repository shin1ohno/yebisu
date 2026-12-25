//! The pad for a permission prompt of a known program: the answers as on the
//! cards, at the same places, and what they answer in a line above them.
use super::{
    PadKey,
    view::{GAP, Pad, line},
};
use crate::{
    app::Smoke,
    core::ask::Facts,
    settings_pages::fonts::TERMINAL_FAMILY,
    shell::{
        attention::{
            facts::{mark, rows},
            verbs::{self, END, LEAST},
        },
        design::{Design, Labels},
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
/// Width of the terminal's face, for the words beside the command.
const ADVANCE: f32 = 0.6;

/// Verb, mark and command over the answers, and their height. `None` when
/// they do not fit whole: the terminal right above shows them too.
pub(super) fn facts(facts: &Facts, design: &Design, width: f32) -> Option<(f32, Div)> {
    let risk = facts.risk().filter(|_| design.risk_mark);
    let verb = match &facts.place {
        Some(folder) => format!("{} in {folder}", facts.verb),
        None => facts.verb.to_owned(),
    };
    let letters = verb.len() + risk.map_or(0, |risk| risk.words().len() + 2);
    let room = width - letters as f32 * text::BASE * ADVANCE - 3. * metric::INLINE_GAP;
    let size = design.subject_size;
    let needed: usize = facts.subject.iter().map(|row| rows(row, size, room)).sum();
    if needed > ROWS || room < width / 3. {
        return None;
    }
    // The same height for one row and for two: nothing below it moves.
    let height = ROWS as f32 * size * LINE + GAP;
    let subject = div()
        .flex_1()
        .min_w_0()
        .font_family(TERMINAL_FAMILY)
        .text_points(size)
        .font_weight(weight::SEMIBOLD)
        .line_height(px(size * LINE))
        .children(facts.subject.iter().map(|row| div().child(row.clone())));
    let words = line(height)
        .items_center()
        .gap(px(metric::INLINE_GAP))
        .pb(px(GAP))
        .children(risk.map(mark))
        .child(
            div()
                .flex_none()
                .text_points(text::BASE)
                .text_color(rgb(color::MUTED))
                .child(verb),
        )
        .child(subject);
    Some((height, words))
}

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
