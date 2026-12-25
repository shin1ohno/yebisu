//! What a node has beyond its box: its label for a screen reader, the styles
//! it takes under the pointer, its picture or shape, and the placeholder of a
//! component yebisu cannot draw.
use super::{Hit, Painter, Route, picture, shape};
use crate::{
    mod_view::{
        Kind, ModViewState, Scene, SceneNode, Style,
        scene::{Look, unknown},
    },
    shell::{
        style::{color, metric, radius, text},
        text_size::TextPoints as _,
    },
};
use gpui::{
    AnyElement, Div, MouseDownEvent, MouseExitEvent, MouseMoveEvent, ScrollEvent, Stateful,
    StyleRefinement, Styled, canvas, div, prelude::*, px, rgb, rgba,
};

/// The least alpha of a fill that stands for a blur: what is behind it must
/// not be read through it.
const FROSTED: u32 = 0xE0;

/// `element`, the box of node `index`, with what its look adds.
pub(super) fn node(
    mut element: Stateful<Div>,
    index: usize,
    node: &SceneNode,
    painter: &Painter,
) -> Stateful<Div> {
    let scene = &painter.scene;
    if let Some((role, label)) = node.spoken() {
        element = element.role(role).aria_label(label);
    }
    element = placed(element, &node.style);
    if !painter.inert {
        element = states(element, scene, &node.look, painter.pointer);
    }
    match node.kind {
        Kind::Image | Kind::Svg => picture::draw(element, index, node, &painter.pictures),
        Kind::Path => shape::draw(element, index, scene),
        Kind::Unknown(component) => element
            .debug_selector(move || format!("mod-unknown-{index}"))
            .overflow_hidden()
            .child(named(unknown(component))),
        _ => element,
    }
}

/// Quiet words in a box, where a mod's component or picture is not drawn.
pub(super) fn named(words: String) -> AnyElement {
    div()
        .px(px(metric::SMALL_INSET))
        .py(px(metric::SMALL_INSET / 2.))
        .border_1()
        .border_color(rgb(color::SEPARATOR))
        .rounded(radius::of(radius::BADGE))
        .text_color(rgb(color::MUTED))
        .text_points(text::SECONDARY)
        .truncate()
        .child(words)
        .into_any_element()
}

fn placed(mut element: Stateful<Div>, style: &Style) -> Stateful<Div> {
    if style.absolute {
        element = element.absolute();
    }
    if let Some(left) = style.left {
        element = element.left(px(left));
    }
    if let Some(top) = style.top {
        element = element.top(px(top));
    }
    if style.clip {
        element = element.overflow_hidden();
    }
    shows(element, style)
}

/// The colours of `style` and whether it is seen: what a state can change
/// without moving anything.
fn shows<E: Styled>(mut element: E, style: &Style) -> E {
    if let Some(background) = fill(style) {
        element = element.bg(rgba(background));
    }
    if let Some(color) = style.color {
        element = element.text_color(rgba(color));
    }
    if let Some(opacity) = style.opacity {
        element = element.opacity(opacity);
    }
    match style.visible {
        Some(true) => element.visible(),
        Some(false) => element.invisible(),
        None => element,
    }
}

/// The fill of a box. GPUI has no blur of what is already drawn, so a box
/// that asks for one hides it instead.
pub(crate) fn fill(style: &Style) -> Option<u32> {
    if style.blur.is_none_or(|radius| radius <= 0.) {
        return style.background;
    }
    let own = style.background.unwrap_or(color::SURFACE << 8);
    Some((own & !0xff) | (own & 0xff).max(FROSTED))
}

/// The styles of `look`'s states. What only the hover of a group shows is
/// always there without a pointer: a finger has no hover.
fn states(mut element: Stateful<Div>, scene: &Scene, look: &Look, pointer: bool) -> Stateful<Div> {
    let of = |index: Option<usize>| scene.node(index?);
    let group = |look: &Look| format!("mod-{}", look.group.as_deref().unwrap_or_default());
    if look.group.is_some() {
        element = element.group(group(look));
    }
    if let Some(hover) = of(look.hover) {
        element = element.hover(|style| shows(style, &hover.style));
    }
    if let Some(active) = of(look.active) {
        element = element.active(|style| shows(style, &active.style));
    }
    let Some(hover) = of(look.group_hover) else {
        return element;
    };
    if pointer {
        element.group_hover(group(&hover.look), |style: StyleRefinement| {
            shows(style, &hover.style)
        })
    } else {
        shows(element, &hover.style)
    }
}

/// An element over the region that says when a pointer comes or a finger
/// takes over, and gets the pictures the scene needs.
pub(super) fn watch(state: &ModViewState, route: Route) -> impl IntoElement + use<> {
    let (pictures, pointer) = (state.pictures.clone(), state.pointer);
    canvas(
        |_, _, _| {},
        move |_, _, window, cx| {
            pictures.load(window, cx);
            let say = move |now: bool, window: &mut gpui::Window, cx: &mut gpui::App| {
                if now != pointer {
                    route(Hit::Pointer(now), window, cx);
                }
            };
            let moved = say.clone();
            window.on_mouse_event(move |_: &MouseMoveEvent, _, window, cx| {
                moved(!window.last_input_was_touch(), window, cx);
            });
            let pressed = say.clone();
            window.on_mouse_event(move |_: &MouseDownEvent, _, window, cx| {
                pressed(!window.last_input_was_touch(), window, cx);
            });
            let scrolled = say.clone();
            window.on_mouse_event(move |_: &ScrollEvent, _, window, cx| {
                scrolled(!window.last_input_was_touch(), window, cx);
            });
            window.on_mouse_event(move |_: &MouseExitEvent, _, window, cx| say(false, window, cx));
        },
    )
    .absolute()
    .size_0()
}
