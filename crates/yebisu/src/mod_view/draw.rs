//! A mod region as GPUI elements. Each node carries the debug selector
//! `mod-node-{index}`; nodes with a callback take taps, and the region takes
//! keys for the node the last tap focused.
mod document;
mod field;
mod list;
mod look;
mod measure;
mod picture;
mod pointer;
mod shape;
mod table;
mod text;

pub(crate) use shape::path;
#[cfg(test)]
pub(crate) use {look::fill, shape::painted};

use super::{
    Kind, Lists, ModViewState, Pictures, Scene, SceneNode, Selection, Style, TextHit, TextLayout,
    TextView, notice, selection::Spot,
};
use crate::shell::{style::text::BASE, text_size::TextPoints};
use gpui::{
    AnyElement, App, ClipboardItem, Div, FocusHandle, Keystroke, OperatingSystem, Pixels, Point,
    Stateful, Window, div, prelude::*, px,
};
use std::{cell::Cell, rc::Rc, sync::Arc};

/// What the drawn region reports to its owner.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Hit {
    /// A tap on node `index`, the innermost node with a callback under it.
    Tap(usize),
    /// A key while the region has focus, with its modifiers (`cmd-f`).
    Key(String),
    /// A press or drag on the selectable text of node `index`.
    Text(usize, TextHit),
    /// What the pointer or a finger does on a link in a text. The owner stops
    /// the event if it takes the press; otherwise it goes on as on other
    /// words.
    Link(LinkAt, LinkPress),
    /// A pointer came over the window, or a finger is used instead.
    Pointer(bool),
    /// The pointer came over node `index`, or left it.
    Hover(usize, bool),
    /// Node `index` was laid out this wide and high.
    Size(usize, f32, f32),
    /// List `index` is drawn at this offset.
    Scroll(usize, f32, f32),
    /// The text of node `index` was laid out.
    Layout(usize, TextLayout),
    /// Rows came out at another height than expected.
    Resized,
}

/// A link in a text, under the pointer or a finger.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LinkAt {
    /// It passed the link check.
    pub(crate) url: String,
    /// What it is drawn as.
    pub(crate) words: String,
    pub(crate) at: Point<Pixels>,
    /// The height of its line.
    pub(crate) line: Pixels,
    /// The text node and the place in it a long press selects from, as off a
    /// link, when the owner shows no card.
    pub(crate) select: Option<(usize, Spot)>,
}

impl LinkAt {
    /// The words, when they are not the address.
    pub(crate) fn label(&self) -> Option<&str> {
        Some(self.words.trim()).filter(|words| *words != self.url)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LinkPress {
    /// The pointer rests on it.
    Over,
    /// A tap or click, with whether it carries Command itself.
    Click(bool),
    /// A secondary click.
    Secondary,
    /// A long press.
    Hold,
}

/// The owner's handler; it decides whether a hit becomes an event.
pub(crate) type Route = Rc<dyn Fn(Hit, &mut Window, &mut App)>;

/// The blocks and pieces of all text views drawn in one frame, twice what one
/// scene may hold. A view the scene draws in many places counts each time, and
/// a table counts its cells.
const UNITS: usize = 12_000;

/// Hands `hit` to the region's state, and what it copies to the clipboard.
/// Whether the region has to be drawn again.
pub(crate) fn deliver(state: &mut ModViewState, hit: Hit, cx: &mut App) -> bool {
    let changed = state.hit(hit);
    if let Some(text) = state.copied.take() {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
    }
    changed
}

/// The dimmed scene while the line is down (design decision 7) or the latest
/// publication was refused.
const FADED_OPACITY: f32 = 0.4;

/// The region `mod-slot`, sized by its parent: the scene's root, and one
/// line when the latest publication was refused.
pub(crate) fn slot(state: &ModViewState, focus: &FocusHandle, route: Route) -> AnyElement {
    let inert = state.inert();
    let scene = state.scene.as_ref();
    if let Some(scene) = scene {
        state.pictures.follow(scene);
    }
    let watch = look::watch(state, route.clone());
    let root = scene.and_then(|scene| {
        let painter = Painter {
            scene: scene.clone(),
            pictures: state.pictures.clone(),
            pointer: state.pointer,
            inert,
            focus: focus.clone(),
            route: route.clone(),
            lists: state.lists.clone(),
            focused: state.focused,
            selection: state.selection,
            copy_on_select: state.copy_on_select,
            units: Rc::new(Cell::new(UNITS)),
        };
        painter.node(scene.root, Room::REGION)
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
                .size_full()
                .when(inert, |scene| scene.opacity(FADED_OPACITY))
                .children(root),
        )
        .children(notice)
        .child(watch)
        .into_any_element()
}

/// The keystroke in GPUI's spelling, the same on every host of this client.
fn key_name(keystroke: &Keystroke) -> String {
    keystroke.unparse(OperatingSystem::Ios)
}

/// What a node's parent gives it to size itself in.
#[derive(Clone, Copy)]
struct Room {
    /// The parent has a height of its own, not its content's.
    definite: bool,
    kind: Kind,
    /// The parent centres its children instead of stretching them.
    center: bool,
    text: Inherited,
}

/// The text a node gets from around it, where it sets none.
#[derive(Clone, Copy)]
struct Inherited {
    /// The size at 100% app zoom.
    points: f32,
    /// 0xRRGGBBAA; the interface's own colour without one.
    color: Option<u32>,
}

impl Inherited {
    fn with(self, style: &Style) -> Self {
        Self {
            points: style.text_size.unwrap_or(self.points),
            color: style.color.or(self.color),
        }
    }
}

impl Room {
    const REGION: Self = Self {
        definite: true,
        kind: Kind::Div,
        center: false,
        text: Inherited {
            points: BASE,
            color: None,
        },
    };

    /// Whether `style` gives a node here a height that is not its content's.
    fn gives_height(self, style: &Style) -> bool {
        style.height.is_some()
            || self.definite
                && (style.fill
                    || match self.kind {
                        Kind::Column => style.grow,
                        Kind::Row => !self.center,
                        _ => false,
                    })
    }

    fn inside(self, node: &SceneNode) -> Self {
        Self {
            // A list's content is as high as its rows.
            definite: node.kind != Kind::List && self.gives_height(&node.style),
            kind: node.kind,
            center: node.style.center,
            text: self.text.with(&node.style),
        }
    }
}

/// Draws one frame. Its clones draw the rows of lists, once their place is
/// known.
#[derive(Clone)]
struct Painter {
    scene: Arc<Scene>,
    pictures: Pictures,
    /// A pointer is used, which can hover.
    pointer: bool,
    inert: bool,
    focus: FocusHandle,
    route: Route,
    lists: Lists,
    focused: Option<usize>,
    selection: Option<Selection>,
    copy_on_select: bool,
    /// What this frame may still draw of its text views, with all clones.
    units: Rc<Cell<usize>>,
}

impl Painter {
    fn node(&self, index: usize, room: Room) -> Option<AnyElement> {
        let node = self.scene.node(index)?;
        if node.kind == Kind::HoverCard {
            return self.node(node.trigger?, room);
        }
        // A placeholder stands for all that is in it, and a list draws the
        // rows on the screen itself.
        let whole = !matches!(node.kind, Kind::Unknown(_)) && node.list.is_none();
        let children = node.children.iter().filter(|_| whole);
        let children = children.filter_map(|&child| self.node(child, room.inside(node)));
        Some(self.element(index, node, room, children.collect()))
    }

    /// Node `index` around its `children`. It takes much stack, so it is not
    /// under way while the nodes inside are made (`depth.rs`).
    #[inline(never)]
    fn element(
        &self,
        index: usize,
        node: &SceneNode,
        room: Room,
        children: Vec<AnyElement>,
    ) -> AnyElement {
        let mut element = div()
            .id(("mod-node", index))
            .debug_selector(move || format!("mod-node-{index}"));
        element = match node.kind {
            Kind::Row => element.flex().flex_row(),
            Kind::Column => element.flex().flex_col(),
            _ => element,
        };
        element = styled(element, &node.style);
        element = look::node(element, index, node, self);
        if let Some(text) = &node.text
            && !matches!(node.kind, Kind::Image | Kind::Svg | Kind::Unknown(_))
        {
            element = element.child(text::line(text, &node.runs));
        }
        if let Some(view) = &node.view {
            element = self.text_view(element, index, view, room.text.with(&node.style).points);
        }
        if let Some(field) = &node.field {
            let caret = !self.inert && !field.readonly && self.focused == Some(index);
            element = field::draw(
                element,
                field,
                room.text.with(&node.style),
                node.style.height.is_some() || node.style.fill || node.style.grow,
                caret.then_some(&self.focus),
            );
        }
        element = match &node.list {
            Some(list) => list::rows(element, index, node, list, room, self),
            None => element.children(children),
        };
        element = measure::node(element, index, node, &self.route);
        if !self.inert && node.hover.is_some() {
            let route = self.route.clone();
            element = element.on_hover(move |over, window, cx| {
                route(Hit::Hover(index, *over), window, cx);
            });
        }
        if !self.inert && (node.click.is_some() || node.takes_keys()) {
            let route = self.route.clone();
            let focus = self.focus.clone();
            let takes_keys = node.takes_keys();
            element = element.on_click(move |_, window, cx| {
                // The innermost node with a callback is the target (R5).
                cx.stop_propagation();
                if takes_keys {
                    focus.focus(window, cx);
                }
                route(Hit::Tap(index), window, cx);
            });
        }
        element.into_any_element()
    }
}

impl Painter {
    fn text_view(
        &self,
        element: Stateful<Div>,
        index: usize,
        view: &TextView,
        points: f32,
    ) -> Stateful<Div> {
        let drawing = document::Drawing {
            index,
            view,
            points,
            selection: self.selection.filter(|selection| selection.node == index),
            layouts: Rc::default(),
        };
        let pointer = (!self.inert).then(|| pointer::Pointer {
            route: self.route.clone(),
            focus: self.focus.clone(),
            copies: view.copy_on_select && self.copy_on_select,
        });
        let (left, blocks) = view.document.drawn_within(self.units.get());
        self.units.set(left);
        drawing.draw(element, blocks, pointer)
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
    if let Some(height) = style.max_height {
        element = element.max_h(px(height));
    }
    // The node itself scrolls: a wrapper would need a size of its own.
    if style.scroll_x {
        element = element.overflow_x_scroll();
    }
    if style.scroll_y {
        element = element.overflow_y_scroll();
    }
    if let Some(lines) = style.lines {
        element = element.line_clamp(lines);
    }
    if let Some(points) = style.text_size {
        element = element.text_points(points);
    }
    if style.padding > 0.0 {
        element = element.p(px(style.padding));
    }
    if style.gap > 0.0 {
        element = element.gap(px(style.gap));
    }
    element
}
