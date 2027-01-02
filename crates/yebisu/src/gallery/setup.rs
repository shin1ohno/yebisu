//! What an entry needs beside its files: what the host does once before it first
//! opens, what only the person can do, and what the host leaves out. The approval is
//! for the steps too, so the card shows all of a command and of a change to a file,
//! with nothing in it that hides.
use super::{look::Look, parts, words};
use crate::{
    remote_scene::letters::in_order,
    shell::{
        style::{metric, radius, text, weight},
        text_size::TextPoints as _,
    },
};
use gpui::{AnyElement, HighlightStyle, Role, StyledText, div, prelude::*, px, rgb};
use yebisu_scene_wire::{GalleryFacts, GalleryItem, GalleryStep, GalleryStepState};

const FONT: &str = "SauceCodePro Nerd Font Mono";

/// Where the steps are shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    /// On the card: nothing that it asks for is done before the answer.
    Card(Occasion),
    /// On the page, with what came of them.
    Page,
}

/// What a card comes for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Occasion {
    /// The entry was never there, or is there no more.
    First,
    /// Another version of it takes the place of the one that is installed.
    Update,
    /// The version that is installed, once more.
    Again,
}

impl Occasion {
    pub(super) const fn of(item: &GalleryItem) -> Self {
        match (item.installed, item.update) {
            (false, _) => Self::First,
            (true, true) => Self::Update,
            (true, false) => Self::Again,
        }
    }
}

/// The state of a step in words. Nothing for one that this version does not know.
pub(super) fn state(state: GalleryStepState) -> Option<&'static str> {
    match state {
        GalleryStepState::Waiting => Some("Not done yet"),
        GalleryStepState::Done => Some("Done"),
        GalleryStepState::Failed => Some("Failed"),
        GalleryStepState::Asks => Some("Waits for your approval"),
        GalleryStepState::Unknown => None,
    }
}

/// Whether nothing of a step is left to do. The host may call one done whose file is
/// another one by now. With a change to show the answer is for that change, so no
/// card says that it is over.
fn is_over(step: &GalleryStep) -> bool {
    step.state == GalleryStepState::Done && step.difference.is_empty()
}

/// A heading and the places of the steps below it.
type Group = (String, Vec<usize>);

/// The steps in the order in which the person needs them. On the card what it asks
/// for comes first, and what is done already last: the host runs that no more.
fn groups(steps: &[GalleryStep], host: &str, place: Place) -> Vec<Group> {
    let of = |is_in: fn(&GalleryStep) -> bool| -> Vec<usize> {
        let steps = steps.iter().enumerate();
        let steps = steps.filter(|(_, step)| is_in(step));
        steps.map(|(at, _)| at).collect()
    };
    let groups = match place {
        Place::Page => vec![(format!("WHAT {host} DOES ONCE TO SET IT UP"), of(|_| true))],
        Place::Card(occasion) => {
            let rest =
                of(|step| !matches!(step.state, GalleryStepState::Asks | GalleryStepState::Done));
            let is_begun = rest.len() < steps.len();
            let still = match occasion {
                Occasion::First if !is_begun => {
                    format!("BEFORE IT FIRST OPENS, {host} DOES THIS ONCE")
                }
                Occasion::Update if !is_begun => format!("TO UPDATE IT, {host} DOES THIS ONCE"),
                _ => format!("{host} STILL DOES THIS ONCE"),
            };
            vec![
                (
                    "IT ASKS FOR THIS NOW".to_owned(),
                    of(|step| step.state == GalleryStepState::Asks),
                ),
                (
                    "YOUR ANSWER IS FOR THIS TOO".to_owned(),
                    of(|step| step.state == GalleryStepState::Done && !is_over(step)),
                ),
                (still, rest),
                (format!("{host} HAS DONE THIS ALREADY"), of(is_over)),
            ]
        }
    };
    groups
        .into_iter()
        .filter(|(_, at)| !at.is_empty())
        .collect()
}

/// The steps that wait for an approval of their own, while the rest may be done.
pub(super) fn asked(steps: &[GalleryStep]) -> Vec<&str> {
    let asked = steps.iter();
    let asked = asked.filter(|step| step.state == GalleryStepState::Asks);
    asked.map(title).collect()
}

fn title(step: &GalleryStep) -> &str {
    if step.title.is_empty() {
        "A step without a name"
    } else {
        &step.title
    }
}

/// Everything about setting up, or nothing for an entry without any of it.
pub(super) fn sections(
    facts: &GalleryFacts,
    host: &str,
    place: Place,
    look: &Look,
) -> Vec<AnyElement> {
    let mut out = Vec::new();
    let id = match place {
        Place::Card(_) => "gallery-card-steps",
        Place::Page => "gallery-steps",
    };
    let groups = groups(&facts.steps, host, place);
    if !groups.is_empty() {
        let groups = groups.into_iter().map(|(heading, steps)| {
            let steps = steps.into_iter();
            let steps = steps.filter_map(|at| Some(step(at, facts.steps.get(at)?, place, look)));
            div()
                .flex()
                .flex_col()
                .gap(px(metric::GAP))
                .child(parts::heading(heading, look))
                .children(steps)
        });
        out.push(
            div()
                .id(id)
                .debug_selector(move || id.into())
                .role(Role::List)
                .flex()
                .flex_col()
                .gap(px(metric::SIDE))
                .children(groups)
                .into_any_element(),
        );
    }
    let lists = [
        ("gallery-yours", "ONLY YOU CAN DO THIS", &facts.yours),
        (
            "gallery-left-out",
            "WHAT IS LEFT OUT, AND WHY",
            &facts.left_out,
        ),
    ];
    for (id, heading, sentences) in lists {
        if !sentences.is_empty() {
            out.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(metric::INLINE_GAP))
                    .child(parts::heading(heading, look))
                    .child(parts::sentences(id, sentences))
                    .into_any_element(),
            );
        }
    }
    out
}

/// Whether the state of a step stands beside it. The heading of a card says what is not
/// done, and no word may say otherwise.
fn is_told(step: &GalleryStep, place: Place) -> bool {
    match (place, step.state) {
        (Place::Page, _) => true,
        (_, GalleryStepState::Waiting) => false,
        (_, GalleryStepState::Done) => is_over(step),
        (_, GalleryStepState::Failed | GalleryStepState::Asks | GalleryStepState::Unknown) => true,
    }
}

/// What came of a step. A change that cannot be shown whole has failed before the
/// answer, and the person has to know why it is left out.
fn outcome(step: &GalleryStep, place: Place) -> Option<&str> {
    let is_told = place == Place::Page || step.state == GalleryStepState::Failed;
    Some(step.outcome.as_str()).filter(|outcome| is_told && !outcome.is_empty())
}

fn step(at: usize, step: &GalleryStep, place: Place, look: &Look) -> AnyElement {
    let muted = |words: String| {
        div()
            .text_points(text::SECONDARY)
            .text_color(rgb(look.muted))
            .child(words)
    };
    let state = state(step.state).filter(|_| is_told(step, place));
    let ink = match step.state {
        GalleryStepState::Done => look.green,
        GalleryStepState::Failed | GalleryStepState::Asks => look.yellow,
        GalleryStepState::Waiting | GalleryStepState::Unknown => look.muted,
    };
    let head = div()
        .flex()
        .gap(px(metric::INLINE_GAP))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .font_weight(weight::SEMIBOLD)
                .child(format!("{}. {}", at + 1, title(step))),
        )
        .children(state.map(|state| div().flex_none().text_color(rgb(ink)).child(state)));
    let has = |text: &str| !text.is_empty();
    let runs = has(&step.command).then(|| {
        let place = if has(&step.folder) {
            format!("A shell runs this in {}:", in_order(&step.folder))
        } else {
            "A shell runs this:".to_owned()
        };
        [muted(place).into_any_element(), code(&step.command, look)]
    });
    let changes = has(&step.file).then(|| {
        let file = in_order(&step.file);
        let what = if has(&step.difference) {
            format!("It changes your file {file}:")
        } else {
            format!("It makes the file {file}.")
        };
        let lines = has(&step.difference).then(|| difference(&step.difference, look));
        [Some(muted(what).into_any_element()), lines]
    });
    let id = match place {
        Place::Card(_) => "gallery-card-step",
        Place::Page => "gallery-step",
    };
    div()
        .id((id, at))
        .debug_selector(move || format!("{id}-{at}"))
        .role(Role::ListItem)
        .flex()
        .flex_col()
        .gap(px(metric::TIGHT_GAP))
        .child(head)
        .children(has(&step.why).then(|| div().child(step.why.clone())))
        .children(runs.into_iter().flatten())
        .children(changes.into_iter().flatten().flatten())
        .children(outcome(step, place).map(|outcome| code(outcome, look)))
        .into_any_element()
}

/// A text of lines as it is run or said. It wraps, so nothing of it is beside the
/// screen.
fn code(text: &str, look: &Look) -> AnyElement {
    let lines: Vec<String> = text.split('\n').map(row).collect();
    frame(look).child(lines.join("\n")).into_any_element()
}

/// A line for the screen, read from its first letter to its last.
fn row(line: &str) -> String {
    let pieces: Vec<String> = words::pieces(line).map(in_order).collect();
    pieces.join("\n")
}

fn difference(text: &str, look: &Look) -> AnyElement {
    let (mut all, mut inks) = (String::with_capacity(text.len()), Vec::new());
    for line in text.split('\n') {
        let ink = match line.as_bytes().first() {
            Some(b'-') => look.red,
            Some(b'+') => look.green,
            _ => look.muted,
        };
        let start = all.len();
        all.push_str(&row(line));
        let style = HighlightStyle {
            color: Some(rgb(ink).into()),
            ..HighlightStyle::default()
        };
        inks.push((start..all.len(), style));
        all.push('\n');
    }
    all.pop();
    let text = StyledText::new(all).with_highlights(inks);
    frame(look).child(text).into_any_element()
}

fn frame(look: &Look) -> gpui::Div {
    div()
        .w_full()
        .p(px(metric::SMALL_INSET))
        .rounded(px(radius::CONTROL))
        .bg(rgb(look.field))
        .font_family(FONT)
        .text_points(text::SECONDARY)
}

/// Cleans a step. Its command and the change to a file keep every line.
pub(super) fn clean(step: GalleryStep) -> GalleryStep {
    GalleryStep {
        title: words::line(&step.title),
        why: words::plain(&step.why),
        command: words::exact(&step.command),
        folder: words::line(&step.folder),
        file: words::line(&step.file),
        difference: words::exact(&step.difference),
        outcome: words::exact(&step.outcome),
        state: step.state,
    }
}

/// Steps that did not go as they should, as reasons why the entry does not work.
pub(super) fn obstacles(steps: &[GalleryStep], host: &str) -> Vec<String> {
    let reasons = steps.iter().filter_map(|step| {
        let title = &step.title;
        match step.state {
            GalleryStepState::Failed => Some(format!(
                "{host} could not do “{title}”. Below is what it said."
            )),
            GalleryStepState::Asks => Some(format!(
                "“{title}” wants to change a file of yours on {host}. It waits for your approval."
            )),
            GalleryStepState::Waiting | GalleryStepState::Done | GalleryStepState::Unknown => None,
        }
    });
    reasons.collect()
}

#[cfg(test)]
#[path = "setup_tests.rs"]
mod tests;
