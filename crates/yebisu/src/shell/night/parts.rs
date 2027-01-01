//! What the night screens are drawn with: glyphs, buttons and rows in the
//! app's own sizes and colours. Every control is 44 pt high and says what it
//! does to VoiceOver.
use super::status::Tone;
use crate::shell::{
    style::{color, metric, radius, text, tint, weight},
    text_size::TextPoints as _,
};
use gpui::{
    AnyElement, Div, ElementId, Rgba, Role, SharedString, Stateful, Svg, div, prelude::*, px, rgb,
    svg,
};
use yebisu_recall::report::Outcome;

/// Icons of the size and stroke of the sidebar's (`sidebar/icons.rs`).
pub(super) const GLYPH: f32 = 20.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Glyph {
    Back,
    Open,
    /// More of it stands below, or less.
    Unfold,
    Fold,
    Play,
    Pause,
    Before,
    After,
    More,
    Clear,
    Refresh,
}

impl Glyph {
    pub(super) fn draw(self, ink: u32) -> Svg {
        let (filled, shape) = match self {
            Self::Back => (false, r#"<path d="m12 4-6 6 6 6"/>"#),
            Self::Open => (false, r#"<path d="m8 5 5 5-5 5"/>"#),
            Self::Unfold => (false, r#"<path d="m5 8 5 5 5-5"/>"#),
            Self::Fold => (false, r#"<path d="m5 12 5-5 5 5"/>"#),
            Self::Play => (true, r#"<path d="M6 3.5v13l10.5-6.5z"/>"#),
            Self::Pause => (true, r#"<path d="M5 3.5h3.5v13H5zM11.5 3.5H15v13h-3.5z"/>"#),
            Self::Before => (true, r#"<path d="M15.5 4v12L7 10zM4.5 4h1.8v12H4.5z"/>"#),
            Self::After => (true, r#"<path d="M4.5 4v12L13 10zM13.7 4h1.8v12h-1.8z"/>"#),
            Self::More => (
                true,
                r#"<circle cx="5" cy="10" r="1.4"/><circle cx="10" cy="10" r="1.4"/><circle cx="15" cy="10" r="1.4"/>"#,
            ),
            Self::Clear => (false, r#"<path d="m6 6 8 8M14 6l-8 8"/>"#),
            Self::Refresh => (
                false,
                r#"<path d="M15.5 10a5.5 5.5 0 1 1-1.8-4.1M15.5 3v3.5H12"/>"#,
            ),
        };
        let paint = if filled {
            r#"fill="white""#
        } else {
            r#"fill="none" stroke="white" stroke-width="1.5""#
        };
        let data = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" {paint}>{shape}</svg>"#
        );
        svg()
            .data(data.as_bytes())
            .size(px(GLYPH))
            .flex_none()
            .text_color(rgb(ink))
    }
}

/// A control: a full touch target with a name for VoiceOver.
pub(super) fn control(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label)
        .relative()
        .min_h(px(metric::TOUCH))
        .min_w(px(metric::TOUCH))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
}

pub(super) fn icon(id: &'static str, glyph: Glyph, label: &'static str) -> Stateful<Div> {
    control(id, label)
        .debug_selector(move || id.into())
        .rounded(px(radius::CONTROL))
        .hover(|button| button.bg(rgb(color::RAISED)))
        .child(glyph.draw(color::TEXT))
}

/// A choice among a few, as a chip that is 32 pt high in a 44 pt target.
pub(super) fn chip(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    chosen: bool,
) -> Stateful<Div> {
    let label = label.into();
    control(id, label.clone()).aria_selected(chosen).child(
        div()
            .h(px(crate::shell::forward_sheet::CHIP_HEIGHT))
            .px(px(metric::INSET))
            .flex()
            .items_center()
            .rounded(px(radius::CONTROL))
            .border_1()
            .when(chosen, |chip| {
                chip.bg::<Rgba>(tint::SELECTED.into())
                    .border_color(rgb(color::ACCENT))
            })
            .when(!chosen, |chip| {
                chip.bg(rgb(color::RAISED)).border_color(rgb(color::RAISED))
            })
            .child(div().whitespace_nowrap().child(label)),
    )
}

/// A button with words: accented when it is the way forward.
pub(super) fn button(id: &'static str, label: impl Into<SharedString>, ink: u32) -> Stateful<Div> {
    let label = label.into();
    control(id, label.clone())
        .debug_selector(move || id.into())
        .px(px(metric::INSET))
        .rounded(px(radius::CONTROL))
        .bg(rgb(color::RAISED))
        .text_color(rgb(ink))
        .child(div().whitespace_nowrap().child(label))
}

/// The heading of a part, as the sidebar's.
pub(super) fn heading(words: impl Into<SharedString>, ink: u32) -> Div {
    div()
        .min_h(px(metric::HEADING_ROW))
        .flex()
        .items_center()
        .text_points(text::SMALL)
        .font_weight(weight::SEMIBOLD)
        .text_color(rgb(ink))
        .child(words.into())
}

pub(super) fn dot(ink: u32) -> Div {
    div()
        .size(px(metric::DOT))
        .flex_none()
        .rounded_full()
        .bg(rgb(ink))
}

/// A note at the top of a screen that the reader must not miss.
pub(super) fn note(words: impl Into<SharedString>, tone: Tone) -> AnyElement {
    let ink = tone_ink(tone);
    div()
        .flex()
        .items_start()
        .gap(px(metric::ROW_GAP))
        .py(px(metric::TIGHT_GAP / 2.))
        .child(div().pt(px(5.)).child(dot(ink).size(px(metric::SMALL_DOT))))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_color(rgb(if tone == Tone::Good {
                    color::MUTED
                } else {
                    color::TEXT
                }))
                .child(words.into()),
        )
        .into_any_element()
}

pub(super) fn tone_ink(tone: Tone) -> u32 {
    match tone {
        Tone::Bad => color::YELLOW,
        Tone::Busy => color::ACCENT,
        Tone::Good => color::GREEN,
    }
}

/// The colour of an outcome, as the sidebar's dots (SidebarSpec.dc.html:38).
pub(super) fn outcome_ink(outcome: Outcome, unknown: bool) -> u32 {
    match outcome {
        Outcome::Unwatched | Outcome::Waits | Outcome::Failed => color::RED,
        // As an idle agent: it goes on only when somebody tells it to.
        Outcome::Stopped | Outcome::Other => color::ACCENT,
        Outcome::Finished => color::GREEN,
        Outcome::Working if !unknown => color::YELLOW,
        Outcome::Working | Outcome::Ended => color::MUTED,
    }
}
