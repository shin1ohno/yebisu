//! What decides a permission question, drawn: the command or file large and
//! in the terminal's face next to the answers, the rest above it.
use super::{Waiting, label};
use crate::{
    core::ask::{Facts, Note, Risk, Shown},
    settings_pages::fonts::TERMINAL_FAMILY,
    shell::{
        design::{self, Design, QuestionForm},
        style::{color, metric, radius, text, weight},
        text_size::TextPoints as _,
    },
};
use gpui::{
    AnyElement, Div, InteractiveElement as _, IntoElement as _, ParentElement as _, Styled as _,
    div, prelude::FluentBuilder as _, px, rgb,
};

/// Width of a character of the terminal's face, as a part of its size.
const ADVANCE: f32 = 0.6;
/// A longer command is read in the whole question.
const SUBJECT_ROWS: usize = 12;
/// Rows of the other lines when the design sets no number.
const NOTE_ROWS: usize = 8;

/// The facts of this question, when the design shows them.
pub(super) fn of(to: &Waiting) -> Option<Facts> {
    if design::current().question_form != QuestionForm::Facts {
        return None;
    }
    to.ask.as_ref()?.facts()
}

/// The mark of a dangerous command, for a card that shows it in a line.
pub(super) fn marked(to: &Waiting) -> Option<Div> {
    let risk = of(to)?.risk().filter(|_| design::current().risk_mark);
    risk.map(mark)
}

/// What the facts say as lines of text, the most telling first.
pub(super) fn told(facts: &Facts) -> Vec<String> {
    let mut lines = vec![facts.subject.join(" ")];
    lines.extend(facts.place.iter().map(|folder| format!("in {folder}")));
    lines.extend(facts.notes.iter().map(|note| {
        let (Note::Why(words) | Note::Change(words) | Note::Told(words)) = note;
        words.clone()
    }));
    lines
}

/// What a name, a line of reasons, the verb and two rows of a command need.
pub(super) fn height(design: &Design) -> f32 {
    let line = std::f32::consts::GOLDEN_RATIO;
    let sizes = text::NAME + small(design) + design.question_size + 2. * design.subject_size;
    sizes * line + 2. * metric::TIGHT_GAP
}

/// Rows of `text` in the terminal's face, broken anywhere.
pub(in crate::shell) fn rows(text: &str, size: f32, room: f32) -> usize {
    let columns = (room / (size * ADVANCE)).floor().max(1.);
    let wide = |c: char| if c.is_ascii() { 1. } else { 2. };
    let needed: f32 = text.chars().map(wide).sum();
    (needed / columns).ceil().max(1.) as usize
}

/// What a dangerous command does, in words on red.
pub(in crate::shell) fn mark(risk: Risk) -> Div {
    div()
        .debug_selector(|| "attention-risk".into())
        .flex_none()
        .px(px(metric::TIGHT_GAP))
        .rounded(px(radius::BADGE))
        .bg(rgb(color::RED))
        .text_points(text::SMALL)
        .font_weight(weight::BOLD)
        .text_color(rgb(color::BACKGROUND))
        .child(risk.words())
}

/// The facts as a card of some width shows them.
pub(super) struct Form {
    facts: Facts,
    /// How many of the notes are shown; the others are counted on the card.
    notes: usize,
    /// The card has room for two things in one line.
    wide: bool,
}

/// The size of what stands around a subject and on the answers of a question
/// that is shown whole: no smaller than the question itself.
pub(super) fn small(design: &Design) -> f32 {
    match design.question_form {
        QuestionForm::Whole => text::SECONDARY,
        QuestionForm::Facts => text::SECONDARY.max(design.question_size - 1.),
    }
}

/// The size of the words on the answers of such a question.
pub(super) fn button(design: &Design) -> f32 {
    match design.question_form {
        QuestionForm::Whole => text::BASE,
        QuestionForm::Facts => text::BASE.max(design.question_size),
    }
}

impl Form {
    /// `None` when the command is too long to stand large on a card.
    pub(super) fn of(facts: Facts, design: &Design, room: f32, expanded: bool) -> Option<Self> {
        let subject = facts.subject.iter();
        let subject: usize = subject
            .map(|line| rows(line, design.subject_size, room))
            .sum();
        if subject > SUBJECT_ROWS {
            return None;
        }
        let most = match design.question_lines {
            _ if expanded => usize::MAX,
            0 => NOTE_ROWS,
            lines => lines,
        };
        let mut used = 0;
        let fits = |note: &&Note| {
            used += match note {
                Note::Change(line) => rows(line, small(design), room),
                Note::Why(words) | Note::Told(words) => label::lines(words, small(design), room),
            };
            used <= most
        };
        let notes = facts.notes.iter().take_while(fits).count();
        let wide = room >= super::verbs::WIDE;
        Some(Self { facts, notes, wide })
    }

    /// How much of the question this is, as `Ask::shown` counts it.
    pub(super) fn shown(&self) -> Shown {
        Shown {
            left: self.facts.notes.len() - self.notes,
            ..Shown::default()
        }
    }

    pub(super) fn draw(&self, design: &Design) -> Div {
        let facts = &self.facts;
        let risk = facts.risk().filter(|_| design.risk_mark);
        let mono = |size: f32, words: &str| {
            div()
                .w_full()
                .font_family(TERMINAL_FAMILY)
                .text_points(size)
                .child(words.to_owned())
        };
        let notes = |change: bool| -> Vec<AnyElement> {
            let mine = move |note: &&Note| matches!(note, Note::Change(_)) == change;
            let notes = facts.notes[..self.notes].iter().filter(mine);
            notes
                .map(|note| match note {
                    Note::Change(row) => {
                        let sign = row.trim_start_matches(|c: char| c.is_ascii_digit());
                        let sign = sign.trim_start().chars().next();
                        mono(small(design), row).text_color(rgb(match sign {
                            Some('+') => color::GREEN,
                            Some('-') => color::RED,
                            _ => color::MUTED,
                        }))
                    }
                    Note::Why(words) | Note::Told(words) => div()
                        .w_full()
                        .text_points(small(design))
                        .text_color(rgb(match note {
                            Note::Told(_) => color::YELLOW,
                            _ => color::MUTED,
                        }))
                        .child(words.clone()),
                })
                .map(|line| line.into_any_element())
                .collect()
        };
        let mark = risk.map(mark);
        let verb = match &facts.place {
            Some(folder) if self.wide => format!("{} in {folder}", facts.verb),
            _ => facts.verb.to_owned(),
        };
        // A folder that breaks in the middle is hard to know again.
        let folder = facts.place.as_ref().filter(|_| !self.wide);
        let folder = folder.map(|folder| {
            div()
                .w_full()
                .text_points(design.question_size)
                .child(format!("in {folder}"))
        });
        let verb = div()
            .flex()
            .items_center()
            .gap(px(metric::INLINE_GAP))
            .children(mark)
            .child(
                div()
                    .min_w_0()
                    .text_points(design.question_size)
                    .font_weight(weight::MEDIUM)
                    .child(verb),
            );
        let subject = div()
            .w_full()
            .when(risk.is_some(), |subject| {
                subject
                    .pl(px(metric::INLINE_GAP))
                    .border_l(px(metric::CURRENT_LINE))
                    .border_color(rgb(color::RED))
            })
            .children(
                facts
                    .subject
                    .iter()
                    .map(|line| mono(design.subject_size, line).font_weight(weight::SEMIBOLD)),
            );
        div()
            .flex()
            .flex_col()
            .w_full()
            .children(notes(false))
            .child(verb)
            .children(folder)
            .child(subject)
            .children(notes(true))
    }
}
