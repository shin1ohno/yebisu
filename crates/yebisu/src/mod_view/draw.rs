//! A mod region as GPUI elements. Each node carries the debug selector
//! `mod-node-{index}`; nodes with a callback take taps, and the region takes
//! keys for the node the last tap focused.
mod list;

use super::{
    Kind, ModViewState, Scene, SceneNode, Style,
    heights::{Region, Scroller, is_text},
    motion::{Looping, looped},
    notice,
    picture::Playing,
};
use crate::{
    motion::Motions,
    shell::list_window::{ListView, ListWindow},
};
use gpui::{
    AnyElement, App, Div, FocusHandle, Keystroke, OperatingSystem, Role, SharedString, Stateful,
    Window, div, prelude::*, px, rgba,
};
use std::{rc::Rc, sync::Arc};

/// What the drawn region reports to its owner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Hit {
    /// A tap on node `index`, the innermost node with a callback under it.
    Tap(usize),
    /// A key while the region has focus, with its modifiers (`cmd-f`).
    Key(String),
}

/// The owner's handler; it decides whether a hit becomes an event.
pub(crate) type Route = Rc<dyn Fn(Hit, &mut Window, &mut App)>;

/// The dimmed scene while the line is down (design decision 7) or the latest
/// publication was refused.
const FADED_OPACITY: f32 = 0.4;

/// The region `mod-slot`, sized by its parent: the scene's root, and one
/// line when the latest publication was refused. A scene taller than `region`
/// scrolls, and its looping nodes move in `motions`.
pub(crate) fn slot(
    state: &ModViewState,
    region: Region,
    motions: &Motions,
    focus: &FocusHandle,
    route: Route,
) -> AnyElement {
    let inert = state.inert();
    let scene = state.scene.as_ref();
    let scroller = &state.scroller;
    let root = scene.and_then(|scene| {
        let heights = scroller.heights(scene, region);
        let height = heights.get(scene.root).copied().flatten();
        let handle = scroller.indicator.handle();
        let shared = Shared {
            scene: scene.clone(),
            inert,
            focus: focus.clone(),
            route: route.clone(),
            scroller: scroller.clone(),
            heights: heights.into(),
        };
        let painter = Painter {
            shared: &shared,
            motions: (!inert).then_some(motions),
            ms: None,
            view: height.map(|height| (ListView::new(handle, region.height), height)),
        };
        // The root fills the region; one that needs more is as tall as it
        // needs, which is what the region scrolls over.
        let tall = scroller.whole().filter(|height| *height > region.height);
        let root = painter.node(scene.root, Room::REGION, Some(0.))?;
        Some(root.when_some(tall, |root, height| root.flex_none().h(px(height))))
    });
    let notice = state
        .notice()
        .map(|words| notice::line(words, scene.is_some()));
    div()
        .id("mod-slot")
        .debug_selector(|| "mod-slot".into())
        .relative()
        .size_full()
        .overflow_hidden()
        .track_focus(focus)
        // A press never takes focus from the terminal by itself: only a tap
        // on a node with a key callback moves it (`Painter::node`).
        .on_any_mouse_down(|_, window, _| window.prevent_default())
        .when(!inert, |region| {
            region.on_key_down(move |event, window, cx| {
                route(Hit::Key(key_name(&event.keystroke)), window, cx);
            })
        })
        .child(
            div()
                .id("mod-scene")
                .size_full()
                .overflow_x_hidden()
                .overflow_y_scroll()
                .track_scroll(scroller.indicator.handle())
                .when(inert, |scene| scene.opacity(FADED_OPACITY))
                .children(root)
                .child(scroller.indicator.thumb()),
        )
        .children(notice)
        .into_any_element()
}

/// The keystroke in GPUI's spelling, the same on every host of this client.
fn key_name(keystroke: &Keystroke) -> String {
    keystroke.unparse(OperatingSystem::Ios)
}

/// What a node's parent gives it to size itself in.
#[derive(Clone, Copy)]
pub(super) struct Room {
    /// The parent has a height of its own, not its content's.
    definite: bool,
    kind: Kind,
    /// The parent centres its children instead of stretching them.
    center: bool,
}

impl Room {
    pub(super) const REGION: Self = Self {
        definite: true,
        kind: Kind::Div,
        center: false,
    };

    /// Whether `style` gives a node here a height that is not its content's.
    pub(super) fn gives_height(self, style: &Style) -> bool {
        style.height.is_some()
            || self.definite
                && (style.fill
                    || match self.kind {
                        Kind::Column => style.grow,
                        Kind::Row => !self.center,
                        _ => false,
                    })
    }

    /// Whether a list here takes what its siblings leave.
    pub(super) fn takes_rest(self) -> bool {
        self.definite && self.kind == Kind::Column
    }

    pub(super) fn inside(self, node: &SceneNode) -> Self {
        Self {
            // A list's content is as high as its rows.
            definite: node.kind != Kind::List && self.gives_height(&node.style),
            kind: node.kind,
            center: node.style.center,
        }
    }
}

/// What every draw of a scene needs, also the motion layer's of one node.
#[derive(Clone)]
pub(super) struct Shared {
    pub(super) scene: Arc<Scene>,
    inert: bool,
    focus: FocusHandle,
    route: Route,
    scroller: Scroller,
    heights: Rc<[Option<f32>]>,
}

/// What every node of one draw needs.
pub(super) struct Painter<'a> {
    shared: &'a Shared,
    /// Where looping nodes and pictures move; `None` in the motion layer.
    motions: Option<&'a Motions>,
    /// The motion layer's time; what stands still is as at 0.
    ms: Option<f64>,
    /// The part of the region on screen and the scene's height, once known.
    view: Option<(ListView, f32)>,
}

#[cfg(test)]
thread_local! {
    /// How many nodes this thread built elements for.
    pub(crate) static BUILT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl<'a> Painter<'a> {
    /// For one node that the motion layer draws, with all its children.
    pub(super) fn alone(shared: &'a Shared, ms: Option<f64>) -> Self {
        Self {
            shared,
            motions: None,
            ms,
            view: None,
        }
    }

    /// Node `index`, whose top is `top` below the region's; `None` inside a
    /// list, which scrolls by itself. A looping one only keeps its place while
    /// the motion layer draws it.
    fn node(&self, index: usize, room: Room, top: Option<f32>) -> Option<Stateful<Div>> {
        let node = self.shared.scene.node(index)?;
        if let Some(ms) = self.ms {
            return Some(looped(self.element(index, node, room, top), node, ms));
        }
        let Some(motions) = self.motions.filter(|_| !node.loops.is_empty()) else {
            return Some(self.element(index, node, room, top));
        };
        // The layer draws all of the node, so nothing in it moves by itself.
        let element = Self::alone(self.shared, None).element(index, node, room, top);
        let key = SharedString::from(format!("mod-{}-{index}", self.shared.scene.generation));
        let looping = Looping {
            shared: self.shared.clone(),
            index,
        };
        let element = element
            .relative()
            .when(motions.takes(&key), Styled::invisible)
            .child(motions.slot(key, true, Rc::new(looping)));
        Some(element)
    }

    /// The element of `node`, still.
    pub(super) fn element(
        &self,
        index: usize,
        node: &SceneNode,
        room: Room,
        top: Option<f32>,
    ) -> Stateful<Div> {
        #[cfg(test)]
        BUILT.with(|built| built.set(built.get() + 1));
        let mut element = div()
            .id(("mod-node", index))
            .debug_selector(move || format!("mod-node-{index}"));
        element = match node.kind {
            Kind::Row => element.flex().flex_row(),
            Kind::Column => element.flex().flex_col(),
            Kind::Button => element
                .role(Role::Button)
                .aria_label(node.text.clone().unwrap_or_default()),
            Kind::Div | Kind::Text | Kind::List | Kind::Image => element,
        };
        element = styled(element, &node.style);
        if let Some(text) = &node.text {
            element = element.child(text.clone());
        }
        if top.is_some() && is_text(node) && self.height(index).is_none() {
            element = element
                .relative()
                .child(self.shared.scroller.measure(index));
        }
        element = match &node.list {
            Some(list) => {
                let children = node.children.iter().map(|&child| {
                    let row = self.node(child, room.inside(node), None);
                    row.map(IntoElement::into_any_element)
                });
                list::rows(element, index, list, &node.style, room, children)
            }
            None => {
                let top = top.map(|top| top + node.style.padding);
                element.children(self.children(index, room.inside(node), top))
            }
        };
        element = element.children(self.picture(index, node));
        if !self.shared.inert && (node.click.is_some() || node.key.is_some()) {
            let route = self.shared.route.clone();
            let focus = self.shared.focus.clone();
            let takes_keys = node.key.is_some();
            element = element.on_click(move |_, window, cx| {
                // The innermost node with a callback is the target (R5).
                cx.stop_propagation();
                if takes_keys {
                    focus.focus(window, cx);
                }
                route(Hit::Tap(index), window, cx);
            });
        }
        element
    }

    fn height(&self, index: usize) -> Option<f32> {
        self.shared.heights.get(index).copied().flatten()
    }

    /// The picture of an image node, once its bytes are here.
    fn picture(&self, index: usize, node: &SceneNode) -> Option<Div> {
        let scene = &self.shared.scene;
        let picture = node.asset.as_ref().and_then(|id| scene.pictures.get(id))?;
        let place = div()
            .relative()
            .size_full()
            .child(picture.element(self.ms.unwrap_or_default()));
        let Some(motions) = self.motions.filter(|_| picture.plays()) else {
            return Some(place);
        };
        let key = SharedString::from(format!("mod-{}-picture-{index}", scene.generation));
        let place = place.when(motions.takes(&key), Styled::invisible);
        Some(place.child(motions.slot(key, true, Rc::new(Playing(picture.clone())))))
    }

    /// The children of `node`, the first of which is at `top`. A stack builds
    /// only those in sight, with empty boxes for the others.
    fn children(&self, index: usize, room: Room, top: Option<f32>) -> Vec<AnyElement> {
        let build = |child: usize, top: Option<f32>| {
            self.node(child, room, top)
                .map(IntoElement::into_any_element)
        };
        let Some(node) = self.shared.scene.node(index) else {
            return Vec::new();
        };
        let view = self.view.filter(|_| node.kind != Kind::Row);
        let (Some((view, length)), Some(top)) = (view, top) else {
            // A centred row's child is lower by half of what it leaves free.
            let inner = self
                .height(index)
                .filter(|_| node.kind == Kind::Row && node.style.center)
                .map(|height| height - 2. * node.style.padding);
            let below = |child| match inner.zip(self.height(child)) {
                Some((inner, child)) => (inner - child) / 2.,
                None => 0.,
            };
            let children = node.children.iter();
            return children
                .filter_map(|&child| build(child, top.map(|top| top + below(child))))
                .collect();
        };
        let gap = if node.kind == Kind::Column {
            node.style.gap
        } else {
            0.
        };
        let mut window = ListWindow::new(view, length).with_gap(gap);
        window.past(top);
        let mut at = top;
        for &child in &node.children {
            let height = self.height(child).unwrap_or_default();
            window.row(height, false, || {
                build(child, Some(at)).unwrap_or_else(|| div().into_any_element())
            });
            at += height + gap;
        }
        window.finish()
    }
}

fn styled(mut element: Stateful<Div>, style: &Style) -> Stateful<Div> {
    if style.fill {
        element = element.size_full();
    }
    if style.full_width {
        element = element.w_full();
    }
    if style.grow {
        element = element.flex_1();
    }
    if style.center {
        element = element.items_center();
    }
    if let Some(width) = style.width {
        element = element.flex_none().w(px(width));
    }
    if let Some(height) = style.height {
        element = element.flex_none().h(px(height));
    }
    if style.padding > 0.0 {
        element = element.p(px(style.padding));
    }
    if style.gap > 0.0 {
        element = element.gap(px(style.gap));
    }
    if let Some(background) = style.background {
        element = element.bg(rgba(background));
    }
    if let Some(color) = style.color {
        element = element.text_color(rgba(color));
    }
    element
}
