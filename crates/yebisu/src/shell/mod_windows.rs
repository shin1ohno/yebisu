//! The windows mods open over the terminal. Each has a title bar to move it,
//! Close, and a corner to resize it when the mod allows that. Where the person
//! put a window is kept under its overlay's ID, so it opens there again.
//!
//! A window belongs to the space its mod published it for: it goes with the
//! space and comes back with it, and a mod that is turned off has none.
mod place;

use super::{
    disconnect::DisconnectFade,
    mod_links::{ModSurface, region},
    mod_panels::mod_label,
    style::{color, metric, radius, shadow, text},
    text_size::TextPoints as _,
};
use crate::{
    app::Smoke,
    layout::Rect,
    mod_view::{self, ModViewState, ModWindow, Place as Space, Scene},
};
use gpui::{
    AnyElement, Context, DispatchPhase, Div, HitboxBehavior, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, Role, Stateful, TouchDragEvent, TouchPhase,
    Window, canvas, div, prelude::*, px, rgb,
};
use place::{Drag, Grip, Place};
use std::{
    collections::BTreeMap,
    rc::Rc,
    sync::{Arc, Weak},
};

/// The windows whose places are kept; a mod can name any number of them.
const PLACES: usize = 64;
/// The corner a finger resizes with.
const CORNER: f32 = 28.;

/// The spaces whose windows are kept while the person is elsewhere.
const SPACES: usize = 8;

/// The copy of a mod, as two can have one name, and the ID of its overlay.
type Key = (String, String);

#[derive(Debug, Default)]
pub(crate) struct ModWindows {
    /// The last one is on top.
    open: Vec<Open>,
    places: BTreeMap<Key, Place>,
    /// Closed by the person, the last closed last. A mod cannot open one
    /// again: it stays closed until the person asks for it in the Mods list.
    closed: Vec<Key>,
    drag: Option<(Key, Drag)>,
    /// The scenes `open` is of, by copy.
    scenes: BTreeMap<String, Weak<Scene>>,
    space: Option<Space>,
    /// The windows of other spaces, the last left last.
    away: Vec<Away>,
    /// Windows that went, for their textures and keys (`settle`).
    gone: Vec<ModViewState>,
}

/// A space's windows while another one is on the screen.
#[derive(Debug)]
struct Away {
    space: Space,
    open: Vec<Open>,
    closed: Vec<Key>,
}

/// One mod whose windows can show.
pub(in crate::shell) struct Showing {
    pub(in crate::shell) copy: String,
    pub(in crate::shell) scene: Arc<Scene>,
    /// Its latest publication was refused, so the scene takes no input.
    pub(in crate::shell) refused: bool,
}

#[derive(Debug)]
struct Open {
    key: Key,
    /// The mod's name, as the Mods list has it.
    name: String,
    window: ModWindow,
    state: ModViewState,
    refused: bool,
}

impl Open {
    /// The mod's own words for the window, where they say more than its name.
    fn title(&self) -> Option<&str> {
        let title = self.window.title.trim();
        (!title.is_empty() && title != self.name.trim()).then_some(title)
    }

    /// What a screen reader calls the window: the mod's name first.
    fn spoken(&self) -> String {
        match self.title() {
            Some(title) => format!("{}: {title}", self.name),
            None => self.name.clone(),
        }
    }
}

impl ModWindows {
    /// The person went to `space`: its own windows come back.
    pub(in crate::shell) fn enter(&mut self, space: &Space) {
        let Some(before) = self.space.replace(space.clone()) else {
            return;
        };
        if before == *space {
            return;
        }
        let mut open = std::mem::take(&mut self.open);
        for open in &mut open {
            open.state.show(false);
            // Only what is on the screen holds pictures.
            self.gone.push(open.state.hand_over());
        }
        let closed = std::mem::take(&mut self.closed);
        if !(open.is_empty() && closed.is_empty()) {
            self.away.push(Away {
                space: before,
                open,
                closed,
            });
        }
        let back = self.away.iter().position(|away| away.space == *space);
        if let Some(back) = back.map(|at| self.away.remove(at)) {
            (self.open, self.closed) = (back.open, back.closed);
        }
        if self.away.len() > SPACES {
            self.away.remove(0);
        }
        for open in &mut self.open {
            open.state.show(true);
        }
        self.scenes.clear();
        self.drag = None;
    }

    /// The space on the screen has this name now.
    pub(in crate::shell) fn locate(&mut self, space: &Space) {
        self.space = Some(space.clone());
    }

    /// The app came to the front, or left it.
    pub(in crate::shell) fn show(&mut self, visible: bool) {
        for open in &mut self.open {
            open.state.show(visible);
        }
    }

    pub(in crate::shell) fn end_unfinished_selections(&mut self) {
        for open in &mut self.open {
            open.state.end_unfinished_selection();
        }
    }

    pub(in crate::shell) fn any(&self) -> bool {
        !self.open.is_empty()
    }

    /// Whether the person sees a window of `copy`.
    pub(in crate::shell) fn shows(&self, copy: &str) -> bool {
        self.open.iter().any(|open| open.key.0 == copy)
    }

    /// What window `overlay` of `copy` was drawn from, while it is open.
    pub(in crate::shell) fn publication(&self, copy: &str, overlay: &str) -> Option<Arc<Scene>> {
        let mut open = self.open.iter();
        open.find(|open| open.key.0 == copy && open.key.1 == overlay)?;
        self.scenes.get(copy)?.upgrade()
    }

    /// Takes the windows that went since the last frame.
    pub(in crate::shell) fn take_gone(&mut self) -> Vec<ModViewState> {
        std::mem::take(&mut self.gone)
    }

    /// Keeps the open windows `keep` says.
    fn keep(&mut self, keep: impl Fn(&Key) -> bool) {
        let open = std::mem::take(&mut self.open).into_iter();
        let (open, gone): (Vec<_>, Vec<_>) = open.partition(|open| keep(&open.key));
        self.open = open;
        self.gone.extend(gone.into_iter().map(|open| open.state));
        let dragged = self.drag.as_ref().map(|(key, _)| key);
        if dragged.is_some_and(|key| !keep(key)) {
            self.drag = None;
        }
    }

    /// Takes the windows of `mods`, each with its latest scene. The windows
    /// of any other mod go.
    fn follow(&mut self, mods: &[Showing]) {
        let here = |copy: &String| mods.iter().any(|shown| shown.copy == *copy);
        self.scenes.retain(|copy, _| here(copy));
        self.keep(|key| here(&key.0));
        for shown in mods {
            self.follow_one(shown);
            for open in &mut self.open {
                if open.key.0 == shown.copy {
                    open.refused = shown.refused;
                }
            }
        }
    }

    fn follow_one(&mut self, Showing { copy, scene, .. }: &Showing) {
        let latest = Arc::downgrade(scene);
        let before = self.scenes.insert(copy.clone(), latest.clone());
        if before.is_some_and(|before| before.ptr_eq(&latest)) {
            return;
        }
        let named = |key: &Key| scene.windows.iter().any(|window| window.id == key.1);
        self.keep(|key| key.0 != *copy || named(key));
        for window in &scene.windows {
            let key = (copy.clone(), window.id.clone());
            if self.closed.contains(&key) {
                continue;
            }
            let at = self.open.iter().position(|open| open.key == key);
            let mut open = at.map_or_else(
                || Open {
                    key: key.clone(),
                    name: String::new(),
                    window: window.clone(),
                    state: ModViewState::default(),
                    refused: false,
                },
                |at| self.open.remove(at),
            );
            open.state.install(Ok((*window.view).clone()));
            open.window = window.clone();
            open.name = mod_label(scene.source.name(), copy);
            let at = at.unwrap_or(self.open.len());
            self.open.insert(at, open);
        }
    }

    fn close(&mut self, key: &Key) {
        self.keep(|open| open != key);
        if self.closed.len() == PLACES {
            self.closed.remove(0);
        }
        self.closed.push(key.clone());
        self.drag = None;
    }

    /// Whether the person closed a window that this mod still publishes.
    fn has_closed(&self, Showing { copy, scene, .. }: &Showing) -> bool {
        let mut windows = scene.windows.iter();
        windows.any(|window| self.closed.contains(&(copy.clone(), window.id.clone())))
    }

    /// The person wants the windows this mod publishes back.
    fn reopen(&mut self, Showing { copy, scene, .. }: &Showing) {
        let named = |id: &str| scene.windows.iter().any(|window| window.id == id);
        self.closed.retain(|key| key.0 != *copy || !named(&key.1));
        self.scenes.remove(copy);
    }

    /// A press on `key`'s window, drawn at `start`: it comes to the front.
    fn press(&mut self, key: &Key, grip: Grip, from: Point<Pixels>, start: Rect) {
        if let Some(at) = self.open.iter().position(|open| open.key == *key) {
            let open = self.open.remove(at);
            self.open.push(open);
            self.drag = Some((key.clone(), Drag { grip, from, start }));
        }
    }

    /// The pointer or finger of the drag is at `to`. Whether there is one.
    fn move_to(&mut self, to: Point<Pixels>) -> bool {
        let Some((key, drag)) = &self.drag else {
            return false;
        };
        if self.places.len() == PLACES && !self.places.contains_key(key) {
            self.places.pop_first();
        }
        self.places.entry(key.clone()).or_default().drag(*drag, to);
        true
    }

    fn touch(&mut self, key: &Key, grip: Grip, event: &TouchDragEvent, start: Rect) {
        match event.phase {
            TouchPhase::Started => self.press(key, grip, event.start_position, start),
            TouchPhase::Moved | TouchPhase::Ended => {
                if self.drag.is_none() {
                    self.press(key, grip, event.start_position, start);
                }
                self.move_to(event.position);
                if event.phase == TouchPhase::Ended {
                    self.drag = None;
                }
            }
            TouchPhase::Cancelled => self.drag = None,
        }
    }
}

impl Smoke {
    /// Whether the Mods list offers the closed windows of mod `id`.
    pub(in crate::shell) fn mod_has_closed_windows(&self, id: &str) -> bool {
        let mods = self.mods_with_windows();
        let mut mods = mods.iter().filter(|shown| shown.copy == id);
        mods.any(|shown| self.shell.mod_windows.has_closed(shown))
    }

    pub(in crate::shell) fn reopen_mod_windows(&mut self, id: &str, cx: &mut Context<Self>) {
        for shown in self.mods_with_windows() {
            if shown.copy == id {
                self.shell.mod_windows.reopen(&shown);
            }
        }
        self.shell.fit.mods_open = false;
        cx.notify();
    }

    /// The mods' windows over the frame, or nothing without any.
    pub(in crate::shell) fn render_mod_windows(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mods = self.mods_with_windows();
        self.shell.mod_windows.follow(&mods);
        if self.shell.mod_windows.open.is_empty() {
            return Vec::new();
        }
        let faded = self.shell.fit.disconnect.fade(self.fit_now()) != DisconnectFade::Visible;
        let copies = self.handoff.copy_on_select;
        let safe = self.mod_window_area(window);
        let windows = &mut self.shell.mod_windows;
        let front_layers = self.front_layers.clone();
        let motions = self.motions.clone();
        let mut drawn = Vec::with_capacity(windows.open.len());
        for open in &mut windows.open {
            let place = windows.places.get(&open.key).copied().unwrap_or_default();
            let rect = place.drawn(&open.window, safe);
            open.state.faded = faded || open.refused;
            open.state.copy_on_select = copies;
            let over = (front_layers.clone(), &motions);
            drawn.push(draw(open, rect, over, cx));
        }
        if windows.drag.is_some() {
            drawn.push(follow_pointer(cx));
        }
        // The last element: what the windows show did no harm.
        drawn.extend(self.mod_load_mark(cx));
        drawn
    }

    /// The part of the app's window that nothing of the system covers.
    pub(crate) fn mod_window_area(&self, window: &Window) -> Rect {
        let viewport = window.viewport_size();
        let insets = self.platform_insets(window);
        let side = |inset: Pixels| f32::from(inset).max(0.);
        let safe = insets.safe_area;
        let (left, top) = (side(safe.left), side(safe.top));
        let bottom = side(safe.bottom.max(insets.ime.bottom));
        Rect::new(
            left,
            top,
            (f32::from(viewport.width) - left - side(safe.right)).max(0.),
            (f32::from(viewport.height) - top - bottom).max(0.),
        )
    }

    fn mod_window_hit(
        &mut self,
        key: &Key,
        hit: mod_view::Hit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let surface = ModSurface::Window(key.0.clone(), key.1.clone());
        let Some(hit) = self.mod_link_hit(&surface, hit, window, cx) else {
            return;
        };
        let origin = matches!(hit, mod_view::Hit::Tap(_) | mod_view::Hit::Key(_))
            .then(|| self.viewed_origin());
        let mut open = self.shell.mod_windows.open.iter_mut();
        let Some(open) = open.find(|open| open.key == *key) else {
            return;
        };
        if let Some(origin) = origin {
            open.state.seen_from(origin);
        }
        if mod_view::deliver(&mut open.state, hit, cx) {
            cx.notify();
        }
    }
}

fn draw(
    open: &mut Open,
    rect: Rect,
    (front_layers, motions): (crate::front_layer::FrontLayers, &crate::motion::Motions),
    cx: &mut Context<Smoke>,
) -> AnyElement {
    let focus = open.state.focus_handle(cx);
    let (weak, key) = (cx.entity().downgrade(), open.key.clone());
    let route: mod_view::Route = Rc::new(move |hit, window, cx| {
        // The view may be gone; nothing to route then.
        let _ = weak.update(cx, |this, cx| this.mod_window_hit(&key, hit, window, cx));
    });
    let bar = title_bar(open, rect, cx);
    // Within its line, below the bar.
    let inside = mod_view::Region {
        width: rect.width - 2. * metric::LINE,
        height: rect.height - 2. * metric::LINE - metric::TOUCH,
    };
    let corner = open.window.resizable;
    let corner = corner.then(|| resize_corner(open, rect, cx));
    let frame = div()
        .id(gpui::ElementId::Name(
            format!("mod-window-{}-{}", open.key.0, open.key.1).into(),
        ))
        .debug_selector(selector(open, ""))
        .absolute()
        .left(px(rect.x))
        .top(px(rect.y))
        .w(px(rect.width))
        .h(px(rect.height))
        .occlude()
        .flex()
        .flex_col()
        .overflow_hidden()
        .rounded(radius::of(radius::CARD))
        .border_1()
        .border_color(rgb(color::SEPARATOR))
        .bg(rgb(color::BACKGROUND))
        .shadow(vec![shadow::POPOVER.box_shadow()]);
    let surface = ModSurface::Window(open.key.0.clone(), open.key.1.clone());
    region(frame, surface, front_layers, cx)
        .child(bar)
        .child(div().flex_1().min_h_0().child(mod_view::slot(
            &open.state,
            inside,
            motions,
            &focus,
            route,
        )))
        .children(corner)
        .into_any_element()
}

/// The debug selector of a part of `open`'s window.
fn selector(open: &Open, part: &str) -> impl FnOnce() -> String + use<> {
    let name = format!("mod-window-{}{part}", open.key.1);
    move || name
}

fn close_button(open: &Open, cx: &mut Context<Smoke>) -> Stateful<Div> {
    let key = open.key.clone();
    div()
        .id("mod-window-close")
        .debug_selector(selector(open, "-close"))
        .role(Role::Button)
        .aria_label(format!("Close {}", open.spoken()))
        .flex_none()
        .h_full()
        .px(px(metric::INSET))
        .flex()
        .items_center()
        .text_color(rgb(color::MUTED))
        .child("Close")
        .on_click(cx.listener(move |this, _, _, cx| {
            this.shell.mod_windows.close(&key);
            cx.stop_propagation();
            cx.notify();
        }))
}

/// The bar with the mod's name, its own title and Close.
fn title_bar(open: &Open, rect: Rect, cx: &mut Context<Smoke>) -> Stateful<Div> {
    div()
        .id("mod-window-title")
        .debug_selector(selector(open, "-title"))
        .role(Role::Group)
        .aria_label(open.spoken())
        .flex_none()
        .h(px(metric::TOUCH))
        .w_full()
        .flex()
        .items_center()
        .bg(rgb(color::RAISED))
        .child(
            grip(open.key.clone(), Grip::Title, rect, cx)
                .flex_1()
                .min_w_0()
                .h_full()
                .pl(px(metric::INSET))
                .flex()
                .items_center()
                .gap(px(metric::INLINE_GAP))
                // The title is the mod's own, so it only gets the room and
                // the look that the name leaves.
                .child(
                    div()
                        .debug_selector(selector(open, "-mod"))
                        .truncate()
                        .text_points(text::NAME)
                        .child(open.name.clone()),
                )
                .children(open.title().map(|title| {
                    div()
                        .debug_selector(selector(open, "-words"))
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_points(text::SECONDARY)
                        .text_color(rgb(color::MUTED))
                        .child(title.to_owned())
                })),
        )
        .child(close_button(open, cx))
}

fn resize_corner(open: &Open, rect: Rect, cx: &mut Context<Smoke>) -> Stateful<Div> {
    grip(open.key.clone(), Grip::Corner, rect, cx)
        .debug_selector(selector(open, "-corner"))
        .role(Role::Button)
        .aria_label(format!("Resize {}", open.spoken()))
        .absolute()
        .right_0()
        .bottom_0()
        .size(px(CORNER))
        .flex()
        .items_end()
        .justify_end()
        .p(px(metric::TIGHT_GAP))
        .child(
            div()
                .size(px(metric::DOT))
                .border_r_2()
                .border_b_2()
                .border_color(rgb(color::MUTED)),
        )
}

/// A part of `key`'s window that moves or resizes it.
fn grip(key: Key, grip: Grip, rect: Rect, cx: &mut Context<Smoke>) -> Stateful<Div> {
    let (pressed, owner) = (key.clone(), cx.entity().downgrade());
    div()
        .id(match grip {
            Grip::Title => "mod-window-move",
            Grip::Corner => "mod-window-resize",
        })
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                // The terminal keeps the keys.
                window.prevent_default();
                cx.stop_propagation();
                this.shell
                    .mod_windows
                    .press(&pressed, grip, event.position, rect);
                cx.notify();
            }),
        )
        .child(
            canvas(
                |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                move |_, hitbox, window, _| {
                    window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                        if phase != DispatchPhase::Bubble
                            || !hitbox.is_hovered_at(event.start_position, window)
                                && event.phase == TouchPhase::Started
                        {
                            return;
                        }
                        // The view may be gone; nothing to move then.
                        let _ = owner.update(cx, |this, cx| {
                            let windows = &mut this.shell.mod_windows;
                            let mine = windows.drag.as_ref().is_some_and(|(dragged, drag)| {
                                *dragged == key && drag.grip == grip
                            });
                            if event.phase != TouchPhase::Started && !mine {
                                return;
                            }
                            window.prevent_default();
                            cx.stop_propagation();
                            windows.touch(&key, grip, event, rect);
                            cx.notify();
                        });
                    });
                },
            )
            .absolute()
            .inset_0(),
        )
}

/// Takes the moves of a drag wherever the pointer is.
fn follow_pointer(cx: &mut Context<Smoke>) -> AnyElement {
    let (moved, released) = (cx.entity().downgrade(), cx.entity().downgrade());
    canvas(
        |_, _, _| {},
        move |_, _, window, _| {
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                if phase != DispatchPhase::Capture {
                    return;
                }
                let _ = moved.update(cx, |this, cx| {
                    let windows = &mut this.shell.mod_windows;
                    if event.pressed_button != Some(MouseButton::Left) {
                        windows.drag = None;
                    } else if windows.move_to(event.position) {
                        cx.notify();
                    }
                });
            });
            window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                    let _ = released.update(cx, |this, cx| {
                        this.shell.mod_windows.move_to(event.position);
                        this.shell.mod_windows.drag = None;
                        cx.notify();
                    });
                }
            });
        },
    )
    .absolute()
    .size_0()
    .into_any_element()
}

#[cfg(test)]
#[path = "mod_windows_probe.rs"]
mod probe;

#[cfg(test)]
#[path = "mod_windows_tests.rs"]
#[allow(clippy::unwrap_used)]
mod tests;
