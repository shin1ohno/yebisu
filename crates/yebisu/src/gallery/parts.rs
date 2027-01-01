//! Buttons, notes and rows that the parts of the gallery share. Every control is
//! 44 points high and says what it is.
use super::{look::Look, words};
use crate::{
    remote_scene::notice::Address,
    shell::{
        style::{metric, radius, text, weight},
        text_size::TextPoints as _,
    },
};
use gpui::{AnyElement, Div, ElementId, Role, SharedString, Stateful, div, prelude::*, px, rgb};
use yebisu_scene_wire::GalleryFacts;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tone {
    /// What the person most likely wants.
    Main,
    Usual,
    Danger,
}

/// A button; the caller adds what it does unless it is off.
pub(super) fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    tone: Tone,
    is_on: bool,
    look: &Look,
) -> Stateful<Div> {
    let (id, label) = (id.into(), label.into());
    let selector = id.to_string();
    div()
        .id(id)
        .debug_selector(move || selector.clone())
        .role(Role::Button)
        .aria_label(label.clone())
        .when(!is_on, |button| {
            button
                .opacity(0.5)
                .a11y_synthetic_children(|builder| builder.parent_node().set_disabled())
        })
        .relative()
        .flex_none()
        .max_w_full()
        .min_h(px(metric::TOUCH))
        .min_w(px(metric::TOUCH))
        .px(px(metric::SIDE))
        .py(px(metric::TIGHT_GAP))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(radius::CONTROL))
        .border_1()
        .font_weight(weight::SEMIBOLD)
        .map(|button| match tone {
            Tone::Main => button
                .bg(rgb(look.accent))
                .border_color(rgb(look.accent))
                .text_color(rgb(look.on_accent)),
            Tone::Usual => button
                .bg(rgb(look.raised))
                .border_color(rgb(look.line))
                .text_color(rgb(look.text)),
            Tone::Danger => button
                .bg(rgb(look.surface))
                .border_color(rgb(look.red))
                .text_color(rgb(look.red)),
        })
        .child(div().min_w_0().child(label))
}

/// A word that is a button, as in the headers of yebisu's sheets.
pub(super) fn plain_button(id: &'static str, label: &'static str, look: &Look) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .role(Role::Button)
        .aria_label(label)
        .relative()
        .h(px(metric::TOUCH))
        .min_w(px(metric::TOUCH))
        .px(px(metric::SMALL_INSET))
        .flex()
        .items_center()
        .justify_center()
        .whitespace_nowrap()
        .font_weight(weight::SEMIBOLD)
        .text_color(rgb(look.accent))
        .child(label)
}

/// A heading as in the Settings sheet.
pub(super) fn heading(words: impl Into<SharedString>, look: &Look) -> AnyElement {
    let words = words.into();
    div()
        .id(ElementId::Name(words.clone()))
        .role(Role::Heading)
        .text_points(text::SMALL)
        .font_weight(weight::SEMIBOLD)
        .text_color(rgb(look.muted))
        .child(words)
        .into_any_element()
}

/// Sentences the person must not miss, in a frame of this colour.
pub(super) fn notes(
    id: &'static str,
    title: impl Into<SharedString>,
    sentences: impl IntoIterator<Item = String>,
    ink: u32,
) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .role(Role::Alert)
        .flex()
        .flex_col()
        .gap(px(metric::TIGHT_GAP))
        .p(px(metric::INSET))
        .rounded(px(radius::CONTROL))
        .border_1()
        .border_color(rgb(ink))
        .child(
            div()
                .font_weight(weight::SEMIBOLD)
                .text_color(rgb(ink))
                .child(title.into()),
        )
        .children(sentences.into_iter().map(|words| div().child(words)))
}

/// Sentences, one below the other.
pub(super) fn sentences(id: &'static str, sentences: &[String]) -> AnyElement {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .flex()
        .flex_col()
        .gap(px(metric::TIGHT_GAP))
        .children(sentences.iter().map(|words| {
            div()
                .flex()
                .gap(px(metric::INLINE_GAP))
                .child(div().flex_none().child("•"))
                .child(div().flex_1().min_w_0().child(words.clone()))
        }))
        .into_any_element()
}

/// Everything that reading the files of an entry told: what the person decides
/// from, so nothing of it is left out.
pub(super) fn facts(facts: &GalleryFacts, look: &Look) -> AnyElement {
    let list = |all: &[String], none: &str| {
        if all.is_empty() {
            none.to_owned()
        } else {
            all.join(", ")
        }
    };
    let writes = if facts.writes_files {
        "Yes"
    } else {
        "None found"
    };
    let mut rows: Vec<(&'static str, String)> = vec![
        ("Programs it starts", list(&facts.runs, "None found")),
        ("Hosts it names", list(&facts.hosts, "None found")),
        ("Writes files", writes.to_owned()),
    ];
    for tool in &facts.tools {
        let state = if tool.missing { "missing" } else { "there" };
        let name = if tool.name.is_empty() {
            "A program"
        } else {
            &tool.name
        };
        rows.push(("Asks for", format!("{name} ({state}): {}", tool.command)));
    }
    if !facts.others.is_empty() {
        rows.push(("Parts by others", list(&facts.others, "")));
    }
    rows.push(("Licence", known(&facts.licence)));
    rows.push(("Files from", known(&facts.source)));
    for note in &facts.notes {
        rows.push(("Note", note.clone()));
    }
    // The approval is for the files with this sum, so it can be compared.
    rows.push(("Sum of its files", known(&words::line(&facts.hash))));
    let row = |(name, value): (&'static str, String)| {
        div()
            .flex()
            .flex_wrap()
            .gap_x(px(metric::GAP))
            .child(
                div()
                    .w(px(130.0))
                    .flex_none()
                    .text_color(rgb(look.muted))
                    .child(name),
            )
            .child(div().flex_1().min_w(px(150.0)).child(value))
    };
    let source = Address::new(&facts.source);
    let open = source.map(|source| {
        button(
            "gallery-source",
            "Read Its Files in Safari",
            Tone::Usual,
            true,
            look,
        )
        .on_click(move |_, _, cx| cx.open_url(source.whole()))
    });
    div()
        .id("gallery-facts")
        .debug_selector(|| "gallery-facts".into())
        .flex()
        .flex_col()
        .gap(px(metric::INLINE_GAP))
        .children(rows.into_iter().map(row))
        .children(open.map(|open| div().flex().child(open)))
        .into_any_element()
}

fn known(words: &str) -> String {
    if words.is_empty() {
        "Not known".to_owned()
    } else {
        words.to_owned()
    }
}
