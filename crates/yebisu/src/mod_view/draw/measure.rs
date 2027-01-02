//! What only this screen knows: how large a node came out, and how its text
//! broke into lines with this iPad's font and text size.
use super::{Hit, Route};
use crate::mod_view::{SceneNode, TextLayout};
use gpui::{Bounds, Div, Pixels, SharedString, Stateful, Window, canvas, prelude::*, px};

/// `element` (node `index`), which tells `route` its size and text layout
/// after each layout. The state drops what did not change.
pub(super) fn node(
    element: Stateful<Div>,
    index: usize,
    node: &SceneNode,
    route: &Route,
) -> Stateful<Div> {
    let sizes = node.size.is_some();
    let text = node.text.clone().filter(|_| node.layout.is_some());
    if !sizes && text.is_none() {
        return element;
    }
    let text = text.map(SharedString::from);
    let padding = node.style.padding;
    let route = route.clone();
    element.child(
        canvas(
            move |bounds, window, cx| {
                if sizes {
                    let (width, height) = (bounds.size.width.into(), bounds.size.height.into());
                    route(Hit::Size(index, width, height), window, cx);
                }
                if let Some(text) = text {
                    let layout = lines(text, bounds, padding, window);
                    route(Hit::Layout(index, layout), window, cx);
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full(),
    )
}

/// All lines of `text` at the width of `bounds`, in the text style in force.
fn lines(
    text: SharedString,
    bounds: Bounds<Pixels>,
    padding: f32,
    window: &mut Window,
) -> TextLayout {
    let style = window.text_style();
    let size = style.font_size.to_pixels(window.rem_size());
    let run = style.to_run(text.len());
    let width = bounds.size.width - px(2. * padding);
    // GPUI's cache forgets that a drawn text was cut after some lines, and
    // would give the cut one back for the same width.
    let uncut = width + px(0.01);
    let shaped = window
        .text_system()
        .shape_text(text, size, &[run], Some(uncut), None)
        .unwrap_or_default();
    let lines: usize = shaped
        .iter()
        .map(|line| line.wrap_boundaries().len() + 1)
        .sum();
    let height = window.line_height() * lines as f32;
    TextLayout {
        width: width.into(),
        height: height.into(),
        lines,
        overflow: height > bounds.size.height - px(2. * padding) + px(0.5),
    }
}
