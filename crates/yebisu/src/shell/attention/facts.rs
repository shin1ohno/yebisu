//! What decides a permission question, drawn: the command or file large and
//! in the terminal's face next to the answers, the rest above it.
use super::Waiting;
use crate::{
    core::ask::{Facts, Note, Risk, Shown},
    settings_pages::fonts::TERMINAL_FAMILY,
    shell::{
        design::{self, Design, QuestionForm},
        measure::{self, Face},
        style::{color, metric, radius, text, weight},
        text_size::TextPoints as _,
    },
};
use gpui::{
    AnyElement, Div, InteractiveElement as _, IntoElement as _, ParentElement as _, Styled as _,
    div, prelude::FluentBuilder as _, px, rgb,
};

/// The rows of a command that a card shows before all are asked for.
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

/// The mark of a dangerous command, however its question is shown.
pub(super) fn marked(to: &Waiting) -> Option<Div> {
    risk(to).map(mark)
}

pub(super) fn risk(to: &Waiting) -> Option<Risk> {
    let read = to.ask.as_ref().filter(|_| design::current().risk_mark);
    read.and_then(|ask| ask.risk)
}

/// What the facts say as lines of text, the most telling first.
pub(super) fn told(facts: &Facts) -> Vec<String> {
    let mut lines = vec![facts.in_a_line().to_owned()];
    lines.extend(facts.place.iter().map(|folder| format!("in {folder}")));
    lines.extend(facts.notes.iter().map(|note| {
        let (Note::Why(words) | Note::Change(words) | Note::Told(words)) = note;
        words.clone()
    }));
    lines
}

/// What a name, the verb, a line of reasons and a row of a command need; on a
/// narrow card the place and the folder have lines of their own.
pub(super) fn height(design: &Design, wide: bool) -> f32 {
    let line = std::f32::consts::GOLDEN_RATIO;
    let sizes = text::NAME + design.question_size + small(design) + design.subject_size;
    let (more, gaps) = match wide {
        true => (0., 3.),
        false => (text::SECONDARY + design.question_size, 4.),
    };
    (sizes + more) * line + gaps * metric::TIGHT_GAP + 2. * metric::LINE
}

/// About how high a row of what a question is about is.
pub(super) fn row(to: &Waiting, design: &Design) -> f32 {
    let size = match of(to) {
        Some(_) => design.subject_size,
        None => design.question_size,
    };
    size * std::f32::consts::GOLDEN_RATIO
}

/// The face of a command, and of the words around it.
pub(in crate::shell) const COMMAND: Face = Face::Terminal(weight::SEMIBOLD);
const CHANGE: Face = Face::Terminal(weight::REGULAR);
const WORDS: Face = Face::Words(weight::REGULAR);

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
    risk: Option<Risk>,
    /// How many lines of the subject and how many of the notes are shown; the
    /// others are counted on the card.
    lines: usize,
    notes: usize,
    /// The agent's reasons stand above the folder. Long ones do not: what is
    /// above the folder does not scroll.
    above: bool,
    /// The card has room for two things in one line.
    wide: bool,
}

/// Rows of reasons that may stand above the folder.
const REASON_ROWS: usize = 2;

/// The notes that stand together on a card.
#[derive(Clone, Copy, PartialEq)]
enum Part {
    Above,
    Before,
    Change,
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
    /// As much of the facts as a card shows at first in `room` points, or all
    /// of them once they were asked for.
    pub(super) fn of(to: &Waiting, design: &Design, room: f32, expanded: bool) -> Option<Self> {
        Some(Self::new((of(to)?, risk(to)), design, room, expanded))
    }

    pub(super) fn new(
        (facts, risk): (Facts, Option<Risk>),
        design: &Design,
        room: f32,
        expanded: bool,
    ) -> Self {
        let fits = |most: usize| {
            let mut used = 0;
            move |rows: usize| {
                used += rows;
                expanded || used <= most
            }
        };
        let around = if risk.is_some() { MARKED } else { 0. };
        let mut fit = fits(SUBJECT_ROWS);
        let subject = facts.subject.iter().take_while(|line| {
            fit(measure::rows(
                line,
                design.subject_size,
                COMMAND,
                room - around,
            ))
        });
        let lines = subject.count();
        let mut fit = fits(match design.question_lines {
            0 => NOTE_ROWS,
            lines => lines,
        });
        let notes = facts.notes.iter().take_while(|note| {
            let (words, face) = match note {
                Note::Change(line) => (line, CHANGE),
                Note::Why(words) | Note::Told(words) => (words, WORDS),
            };
            fit(measure::rows(words, small(design), face, room))
        });
        let reasons = facts.notes.iter().filter_map(|note| match note {
            Note::Why(words) => Some(measure::rows(words, small(design), WORDS, room)),
            _ => None,
        });
        Self {
            lines,
            notes: notes.count(),
            above: design.reason_first && reasons.sum::<usize>() <= REASON_ROWS,
            wide: room >= super::verbs::WIDE,
            risk,
            facts,
        }
    }

    /// Without the folder, which each of several agents tells in a row.
    pub(super) fn without_place(mut self) -> Self {
        self.facts.place = None;
        self
    }

    /// How much of the question this is, as `Ask::shown` counts it.
    pub(super) fn shown(&self) -> Shown {
        let all = self.facts.subject.len() + self.facts.notes.len();
        Shown {
            left: all - self.lines - self.notes,
            ..Shown::default()
        }
    }

    /// What the agent wants, whether that is dangerous, and where.
    pub(super) fn head(&self, design: &Design) -> Div {
        let facts = &self.facts;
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
            .children(self.risk.map(mark))
            .child(
                div()
                    .min_w_0()
                    .text_points(design.question_size)
                    .font_weight(weight::MEDIUM)
                    .child(verb),
            );
        div()
            .flex()
            .flex_none()
            .flex_col()
            .w_full()
            .children(self.notes(design, Part::Above))
            .child(verb)
            .children(folder)
    }

    /// The reasons and warnings, or the rows of a change.
    fn notes(&self, design: &Design, part: Part) -> Vec<AnyElement> {
        let mine = move |note: &&Note| {
            part == match note {
                Note::Change(_) => Part::Change,
                Note::Why(_) if self.above => Part::Above,
                Note::Why(_) | Note::Told(_) => Part::Before,
            }
        };
        let notes = self.facts.notes[..self.notes].iter().filter(mine);
        notes
            .map(|note| match note {
                Note::Change(row) => {
                    let sign = row.trim_start();
                    let sign = sign.trim_start_matches(|c: char| c.is_ascii_digit());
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
    }

    /// The words under the head, which stands still while these scroll: what is
    /// said of the command first, so that the command is next to the answers.
    pub(super) fn draw(&self, design: &Design) -> Div {
        let line = |line: &String| mono(design.subject_size, line).font_weight(weight::SEMIBOLD);
        let lines = self.facts.subject[..self.lines].iter().map(line);
        // Of a line that is too long itself its beginning, and it is counted
        // as one that is missing.
        let begins = self.facts.subject.first().filter(|_| self.lines == 0);
        let begins = begins.map(|first| line(first).line_clamp(SUBJECT_ROWS).text_ellipsis());
        let subject = div()
            .w_full()
            .when(self.risk.is_some(), |subject| {
                subject
                    .pl(px(metric::INLINE_GAP))
                    .border_l(px(metric::CURRENT_LINE))
                    .border_color(rgb(color::RED))
            })
            .children(lines)
            .children(begins);
        div()
            .flex()
            .flex_none()
            .flex_col()
            .w_full()
            .children(self.notes(design, Part::Before))
            .child(subject)
            .children(self.notes(design, Part::Change))
    }
}

/// The room beside a command that has a red line in front of it.
const MARKED: f32 = metric::INLINE_GAP + metric::CURRENT_LINE;

/// A row of a terminal; an empty one keeps its height.
fn mono(size: f32, words: &str) -> Div {
    div()
        .w_full()
        .font_family(TERMINAL_FAMILY)
        .text_points(size)
        .child(match words {
            "" => "\u{a0}".to_owned(),
            words => words.to_owned(),
        })
}
