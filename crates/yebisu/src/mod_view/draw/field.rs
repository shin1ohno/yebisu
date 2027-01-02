//! An input or text area: its text, selection and caret. The caret is where
//! the text's own layout puts the character.
use super::Inherited;
use crate::{
    mod_view::scene::Field,
    shell::{
        style::{color, metric, radius, tint},
        text_size,
    },
};
use gpui::{
    AnyElement, Bounds, Div, FocusHandle, HighlightStyle, Hsla, Rgba, Stateful, StyledText, canvas,
    div, fill, prelude::*, px, relative, rgb, rgba, size,
};

const LINE: f32 = 1.5;
/// How strong the selection is in the field's own text colour, as the
/// terminal's selection is in the accent.
const SELECTED: f32 = tint::SELECTION.alpha;

/// `element` as the field. `focus` is the region's while the field may show
/// its caret.
pub(super) fn draw(
    element: Stateful<Div>,
    field: &Field,
    own: Inherited,
    has_height: bool,
    focus: Option<&FocusHandle>,
) -> Stateful<Div> {
    let points = text_size::drawn(own.points);
    let line = points * LINE;
    let ink = own.color.map(rgba);
    let text = StyledText::new(field.text.clone());
    let layout = text.layout().clone();
    let selected = field.selected.clone().filter(|_| !field.empty);
    let text = text.with_highlights(selected.map(|range| {
        let over = ink.map_or(Hsla::from(tint::SELECTION), |ink| {
            Rgba { a: SELECTED, ..ink }.into()
        });
        let style = HighlightStyle {
            background_color: Some(over),
            ..HighlightStyle::default()
        };
        (range, style)
    }));
    let caret = focus.map(|focus| {
        let focus = focus.clone();
        let at = if field.empty { 0 } else { field.caret };
        let ink = ink.unwrap_or(rgb(color::ACCENT));
        canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                if !focus.is_focused(window) {
                    return;
                }
                if let Some(origin) = layout.position_for_index(at) {
                    let caret = size(px(metric::CURRENT_LINE), layout.line_height());
                    window.paint_quad(fill(Bounds::new(origin, caret), ink));
                }
            },
        )
        .absolute()
        .size_0()
    });
    let text: AnyElement = div()
        .debug_selector(|| "mod-field-text".into())
        .map(|text| {
            if field.wrap {
                text.flex_1().min_w_0()
            } else {
                text.flex_none().whitespace_nowrap()
            }
        })
        // Room for the caret after the last character.
        .pr(px(metric::CURRENT_LINE))
        .when(field.empty, |text| text.text_color(rgb(color::MUTED)))
        .child(text)
        .children(caret)
        .into_any_element();
    let inset = 2. * (metric::TIGHT_GAP + metric::LINE);
    let rows = line * field.rows as f32 + px(inset);
    let (least, most) = field.heights.unwrap_or_default();
    // One element scrolls both ways, so a text keeps its place when only
    // its wrapping changes.
    element
        .flex()
        .items_start()
        .min_w_0()
        .overflow_y_scroll()
        .when(!field.wrap, |field| field.overflow_x_scroll())
        .when(!has_height, |element| {
            let least = rows.max(px(least));
            let element = element.flex_none().min_h(least);
            if field.heights.is_some() {
                element.max_h(px(most).max(least))
            } else {
                element
            }
        })
        .px(px(metric::SMALL_INSET))
        .py(px(metric::TIGHT_GAP))
        .border_1()
        .border_color(rgb(color::SLATE))
        .rounded(radius::of(radius::CONTROL))
        .text_size(points)
        .line_height(relative(LINE))
        .child(text)
}
