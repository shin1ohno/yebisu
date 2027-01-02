//! The Display page's rows for the terminal font's weights, letter spacing
//! and character shapes. A row is shown only when the font has a choice.
use super::{button, choice_row, segment, segments};
use crate::{
    app::Smoke,
    settings::{
        Values,
        font::{Key, TerminalFont},
    },
    settings_pages::fonts::TERMINAL_FAMILY,
    shell::style::{color, metric, radius},
};
use gpui::{
    Context, Div, Font, FontId, FontWeight, Role, SharedString, Stateful, Toggled, Window, div,
    prelude::*, px, rgb,
};

/// One tap on Narrower or Wider, in percent.
const SPACING_STEP: u16 = 5;

/// Characters the bundled font draws in a second shape: the OpenType tag, the
/// sample and its spoken name (`terminal_font_tests.rs` reads the font file).
const SHAPES: [(&str, &str, &str); 8] = [
    ("cv01", "a", "Other a"),
    ("cv02", "g", "Other g"),
    ("cv04", "i l", "Other i and l"),
    ("zero", "0", "Other zero"),
    ("cv17", "1", "Other one"),
    ("cv15", "*", "Other asterisk"),
    ("cv16", "$", "Other dollar"),
    ("cv14", "-", "Other hyphen"),
];

/// The weights that `font`'s family draws in faces of their own, lightest
/// first. A family resolves every weight to its nearest face, so a run of
/// weights with one id is one face, named by its usual weight.
fn faces(font: &Font, resolve: impl Fn(&Font) -> FontId) -> Vec<(u16, FontId)> {
    let mut faces: Vec<(Vec<u16>, FontId)> = Vec::new();
    for weight in (100..=900).step_by(100) {
        let id = resolve(&weighted(font, weight));
        match faces.last_mut() {
            Some((weights, last)) if *last == id => weights.push(weight),
            _ => faces.push((vec![weight], id)),
        }
    }
    let name = |weights: Vec<u16>| {
        [400, 700]
            .into_iter()
            .find(|usual| weights.contains(usual))
            .or_else(|| weights.into_iter().min_by_key(|w| w.abs_diff(400)))
    };
    faces
        .into_iter()
        .filter_map(|(weights, id)| Some((name(weights)?, id)))
        .collect()
}

fn weighted(font: &Font, weight: u16) -> Font {
    Font {
        weight: FontWeight(f32::from(weight)),
        ..font.clone()
    }
}

fn weight_name(weight: u16) -> &'static str {
    match weight {
        ..=149 => "Thin",
        150..=249 => "Extra light",
        250..=349 => "Light",
        350..=449 => "Regular",
        450..=549 => "Medium",
        550..=649 => "Semibold",
        650..=749 => "Bold",
        750..=849 => "Extra bold",
        850.. => "Black",
    }
}

/// The weight bold text gets when none is chosen, for regular text at `weight`.
fn automatic_bold(font: &Font) -> Font {
    Font {
        weight: crate::theme::bold_font_weight(font.weight),
        ..font.clone()
    }
}

impl Smoke {
    pub(super) fn settings_terminal_face(
        &self,
        values: &Values,
        enabled: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let face = values.font.face();
        let resolve = |font: &Font| window.text_system().resolve_font(font);
        let faces = faces(&face, resolve);
        let mut view = div().flex().flex_col();
        if faces.len() > 1 {
            let auto = resolve(&automatic_bold(&face));
            let bold = values
                .font
                .bold_weight
                .map_or(auto, |weight| resolve(&weighted(&face, weight)));
            view = view
                .child(self.weight_row(
                    "Text weight",
                    "text",
                    &faces,
                    resolve(&face),
                    enabled,
                    cx,
                    |weight, _| (Key::Weight, Some(weight)),
                ))
                .child(
                    self.weight_row("Bold weight", "bold", &faces, bold, enabled, cx, {
                        // The weight bold has anyway is not stored as a choice.
                        move |weight, id| (Key::BoldWeight, (id != auto).then_some(weight))
                    }),
                );
        }
        view.child(self.spacing_row(values.font.cell_width, enabled, cx))
            .children(
                (values.font.family == TERMINAL_FAMILY)
                    .then(|| self.shapes_row(&values.font, enabled, cx)),
            )
    }

    #[allow(clippy::too_many_arguments)]
    fn weight_row(
        &self,
        title: &'static str,
        id: &'static str,
        faces: &[(u16, FontId)],
        current: FontId,
        enabled: bool,
        cx: &mut Context<Self>,
        choice: impl Fn(u16, FontId) -> (Key, Option<u16>),
    ) -> Div {
        let mut options = segments(title).flex_wrap();
        for &(weight, face) in faces {
            let (key, stored) = choice(weight, face);
            options = options.child(
                segment(
                    format!("settings-{id}-weight-{weight}"),
                    weight_name(weight),
                    face == current,
                    enabled,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.change_settings_font(
                        key,
                        |font| match (key, stored) {
                            (Key::Weight, Some(weight)) => font.weight = weight,
                            _ => font.bold_weight = stored,
                        },
                        cx,
                    );
                })),
            );
        }
        choice_row(title, None, options)
    }

    fn spacing_row(&self, percent: u16, enabled: bool, cx: &mut Context<Self>) -> Div {
        let (low, high) = TerminalFont::CELL_WIDTHS.into_inner();
        let narrower = percent.saturating_sub(SPACING_STEP).max(low);
        let wider = percent.saturating_add(SPACING_STEP).min(high);
        let mut options = div()
            .id("settings-spacing")
            .role(Role::Group)
            .aria_label("Letter spacing")
            .flex()
            .flex_shrink_0()
            .gap(px(metric::INLINE_GAP));
        for (id, label, spoken, target) in [
            ("narrower", "Narrower", "Narrower letters", narrower),
            ("reset", "100%", "Normal letter spacing", 100),
            ("wider", "Wider", "Wider letters", wider),
        ] {
            options = options.child(
                button(
                    format!("settings-spacing-{id}"),
                    label,
                    enabled && target != percent,
                )
                .aria_label(spoken)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.change_settings_font(Key::CellWidth, |font| font.cell_width = target, cx);
                })),
            );
        }
        choice_row(format!("Letter spacing: {percent}%"), None, options)
    }

    fn shapes_row(&self, font: &TerminalFont, enabled: bool, cx: &mut Context<Self>) -> Div {
        let mut options = div()
            .id("settings-shapes")
            .role(Role::Group)
            .aria_label("Character shapes")
            .flex()
            .flex_wrap()
            .gap(px(metric::SEGMENT_INSET));
        // Each sample shows the shape a tap gives, on or not. One face draws
        // them all, because no two of the features change one character.
        let samples = TerminalFont {
            family: font.family.clone(),
            features: SHAPES.map(|(tag, ..)| tag.to_owned()).to_vec(),
            ..TerminalFont::default()
        }
        .face();
        for (tag, sample, spoken) in SHAPES {
            let toggle = shape_toggle(tag, sample, spoken, font.has_feature(tag), enabled);
            options = options.child(toggle.font(samples.clone()).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.change_settings_font(Key::Features, |font| font.toggle_feature(tag), cx);
                },
            )));
        }
        choice_row(
            "Character shapes",
            Some("Other shapes this font has. Tap one to use it."),
            options,
        )
    }
}

fn shape_toggle(
    tag: &'static str,
    sample: &'static str,
    spoken: &'static str,
    on: bool,
    enabled: bool,
) -> Stateful<Div> {
    let id = format!("settings-shape-{tag}");
    div()
        .id(SharedString::from(id.clone()))
        .debug_selector(move || id)
        .role(Role::Button)
        .aria_label(spoken)
        .aria_toggled(if on { Toggled::True } else { Toggled::False })
        .when(!enabled, |toggle| {
            toggle.a11y_synthetic_children(|builder| builder.parent_node().set_disabled())
        })
        .min_w(px(metric::TOUCH))
        .h(px(metric::TOUCH))
        .px(px(metric::SMALL_INSET))
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius::of(radius::CONTROL))
        .border_1()
        .border_color(rgb(if on { color::ACCENT } else { color::RAISED }))
        .text_color(rgb(if on { color::TEXT } else { color::MUTED }))
        .child(sample)
}

#[cfg(test)]
#[path = "../tests/terminal_font.rs"]
pub(super) mod tests;
