//! What an entry needs beside its files: what the host does once before it first
//! opens, what only the person can do, and what the host leaves out. The approval is
//! for the steps too, so the card shows all of a command and of a change to a file,
//! with nothing in it that hides.
use super::{look::Look, parts, words};
use crate::shell::{
    style::{metric, radius, text, weight},
    text_size::TextPoints as _,
};
use gpui::{AnyElement, Role, div, prelude::*, px, rgb};
use yebisu_scene_wire::{GalleryFacts, GalleryStep, GalleryStepState};

const FONT: &str = "SauceCodePro Nerd Font Mono";

/// Where the steps are shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    /// On the card: nothing of them is done before the answer.
    Card,
    /// On the page, with what came of them.
    Page,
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

/// Everything about setting up, or nothing for an entry without any of it.
pub(super) fn sections(
    facts: &GalleryFacts,
    host: &str,
    place: Place,
    look: &Look,
) -> Vec<AnyElement> {
    let mut out = Vec::new();
    if !facts.steps.is_empty() {
        let (id, heading) = match place {
            Place::Card => (
                "gallery-card-steps",
                format!("BEFORE IT FIRST OPENS, {host} DOES THIS ONCE"),
            ),
            Place::Page => (
                "gallery-steps",
                format!("WHAT {host} DOES ONCE TO SET IT UP"),
            ),
        };
        let steps = facts.steps.iter().enumerate();
        let steps = steps.map(|(at, one)| step(at, one, place, look));
        out.push(
            div()
                .id(id)
                .debug_selector(move || id.into())
                .role(Role::List)
                .flex()
                .flex_col()
                .gap(px(metric::GAP))
                .child(parts::heading(heading, look))
                .children(steps)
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

fn step(at: usize, step: &GalleryStep, place: Place, look: &Look) -> AnyElement {
    let muted = |words: String| {
        div()
            .text_points(text::SECONDARY)
            .text_color(rgb(look.muted))
            .child(words)
    };
    let title = if step.title.is_empty() {
        "A step without a name"
    } else {
        &step.title
    };
    let state = state(step.state).filter(|_| place == Place::Page);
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
                .child(format!("{}. {title}", at + 1)),
        )
        .children(state.map(|state| div().flex_none().text_color(rgb(ink)).child(state)));
    let has = |text: &str| !text.is_empty();
    let runs = has(&step.command).then(|| {
        let place = if has(&step.folder) {
            format!("A shell runs this in {}:", step.folder)
        } else {
            "A shell runs this:".to_owned()
        };
        [muted(place).into_any_element(), code(&step.command, look)]
    });
    let changes = has(&step.file).then(|| {
        let what = if has(&step.difference) {
            format!("It changes your file {}:", step.file)
        } else {
            format!("It makes the file {}.", step.file)
        };
        let lines = has(&step.difference).then(|| difference(&step.difference, look));
        [Some(muted(what).into_any_element()), lines]
    });
    div()
        .id(("gallery-step", at))
        .role(Role::ListItem)
        .flex()
        .flex_col()
        .gap(px(metric::TIGHT_GAP))
        .child(head)
        .children(has(&step.why).then(|| div().child(step.why.clone())))
        .children(runs.into_iter().flatten())
        .children(changes.into_iter().flatten().flatten())
        .children((place == Place::Page && has(&step.outcome)).then(|| code(&step.outcome, look)))
        .into_any_element()
}

/// A text of lines as it is run or said. It wraps, so nothing of it is beside the
/// screen.
fn code(text: &str, look: &Look) -> AnyElement {
    let lines = text.split('\n');
    frame(look).children(lines.map(row)).into_any_element()
}

/// A line; an empty one has its height as well.
fn row(line: &str) -> gpui::Div {
    let line = if line.is_empty() { " " } else { line };
    div().w_full().child(line.to_owned())
}

fn difference(text: &str, look: &Look) -> AnyElement {
    let lines = text.split('\n').map(|line| {
        let ink = match line.as_bytes().first() {
            Some(b'-') => look.red,
            Some(b'+') => look.green,
            _ => look.muted,
        };
        row(line).text_color(rgb(ink))
    });
    frame(look).children(lines).into_any_element()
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
