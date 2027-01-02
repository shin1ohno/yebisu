//! Option E (#238), E-1 spike: draw what `yebisu-mod-renderer` adopted into a
//! reserved layout region and route taps and keys back as event target IDs.
//!
//! The iPad never runs mod code. A runner on the host publishes element
//! descriptions; `CopyReceiver` (yebisu-modhost) validates and adopts them;
//! `scene` turns the adopted root view into the closed set of boxes this
//! prototype draws; `draw` makes GPUI elements of it; `events` queues the
//! taps and keys the runner receives back. Decoding runs on a background task
//! and the UI thread only swaps in the latest scene (AGENTS.md mailbox rule).
mod depth;
mod draw;
mod events;
pub(crate) mod fixtures;
mod heights;
mod keep;
mod lists;
pub(crate) mod load_guard;
mod markdown;
mod motion;
mod notice;
pub(crate) mod pictures;
mod reports;
mod scene;
mod selection;
mod tables;

pub(crate) use draw::{Hit, LinkAt, LinkPress, Route, deliver, slot};
pub(crate) use events::{EventKind, EventQueue, ModEvent, Origin, TextLayout};
pub(crate) use fixtures::{Fixture, Session};
pub(crate) use heights::{Region, Scroller};
pub(crate) use keep::Place;
pub(crate) use lists::Lists;
pub(crate) use notice::{CODES, plain_name, reason};
pub(crate) use pictures::Pictures;
#[cfg(test)]
pub(crate) use scene::DECODED;
pub(crate) use scene::{Kind, ModWindow, Scene, SceneNode, Style, TextView};
pub(crate) use selection::{Selection, TextHit};
pub(crate) use tables::tables;

use gpui::App;
use std::sync::Arc;
pub(crate) use yebisu_mod_wire as wire;

/// Why a publication cannot be drawn, or a fixture cannot be built.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub(crate) enum Error {
    #[error("refused: {0}")]
    Renderer(#[from] yebisu_mod_renderer::Error),
    #[error("wire: {0}")]
    Wire(#[from] wire::Error),
    #[error("the publication has no view")]
    NoView,
    #[error("{0:?} is not supported yet")]
    UnsupportedComponent(wire::Component),
    #[error("{0} is not supported yet")]
    UnsupportedOp(String),
    #[error("style {0} needs exactly one argument of its kind")]
    StyleArgument(String),
    #[error("unknown mod fixture {0}")]
    UnknownFixture(String),
    /// The pinned wire's `LIST_ITEMS`.
    #[error("a list has {0} rows; {max} is the most", max = wire::limits::LIST_ITEMS)]
    TooManyRows(usize),
    #[error("the runner cannot be told of a {0} yet")]
    NoAction(&'static str),
    #[error("{0} stopped yebisu while it loaded, so it was skipped")]
    Skipped(String),
    #[error("the loading marker: {0}")]
    Marker(String),
}
pub(crate) type Result<T> = std::result::Result<T, Error>;

/// A key a mod brings along: its action's name and the chord, in the
/// spelling of Herdr's `[keys]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ModKey {
    pub(crate) action: String,
    pub(crate) chord: String,
}

/// The key that copies a selection, as `Hit::Key` spells it.
const COPY: &str = "cmd-c";

/// What the shell keeps for one mod region.
#[derive(Debug, Default)]
pub(crate) struct ModViewState {
    /// The mod's copy on its host; empty before it says who it is.
    pub(crate) id: String,
    /// The person turned the mod off.
    pub(crate) off: bool,
    /// The mod's own default keys. The pinned wire does not carry them.
    pub(crate) keys: Vec<ModKey>,
    /// The latest scene that could be drawn; a newer one replaces it whole.
    pub(crate) scene: Option<Arc<Scene>>,
    /// Why the latest publication was refused. The last scene stays, dimmed
    /// and without input, until a good publication clears this.
    pub(crate) error: Option<Error>,
    pub(crate) events: EventQueue,
    /// The node that receives keys: the last tapped node with a key callback.
    pub(crate) focused: Option<usize>,
    /// The line is down: the region is drawn dimmed and takes no input.
    pub(crate) faded: bool,
    /// The QA fixture request was read (once per process).
    pub(crate) requested: bool,
    /// The region's focus: keys reach the focused node only while it holds it.
    pub(crate) focus: Option<gpui::FocusHandle>,
    pub(crate) selection: Option<Selection>,
    /// The person's Copy on selection setting.
    pub(crate) copy_on_select: bool,
    /// Text for the clipboard; `deliver` takes it there.
    copied: Option<String>,
    /// The runner's boot before the drawn one: it never publishes again.
    retired: Option<wire::Id128>,
    /// The refusals already in the diagnostics log, at most one per code.
    logged: Vec<&'static str>,
    /// A pointer is used, which can hover; a finger cannot.
    pub(crate) pointer: bool,
    pub(crate) pictures: Pictures,
    /// Where the lists are scrolled to.
    pub(crate) lists: Lists,
    /// How far the region itself is, when its view is taller.
    pub(crate) scroller: Scroller,
    /// What the runner knows of the drawn nodes.
    reports: reports::Reports,
    /// The runner was told that nobody sees the region.
    hidden: bool,
    origin: Option<Arc<Origin>>,
    /// The space the drawn view belongs to, and the views of others.
    place: Option<Place>,
    kept: Vec<keep::View>,
    /// The drawn view came along from another space.
    carried: bool,
    /// The newest publication of the runner, in whichever space. A runner
    /// never reuses a generation, so an older one is an older publication.
    newest: Option<(scene::Source, u64, u64)>,
}

impl ModViewState {
    /// The state of mod `id` before it published anything.
    pub(crate) fn of(id: &str) -> Self {
        Self {
            id: id.into(),
            ..Self::default()
        }
    }

    /// Whether a mod is here, drawn or refused.
    pub(crate) fn known(&self) -> bool {
        !self.id.is_empty() || self.scene.is_some() || self.error.is_some()
    }

    /// The region's focus handle; all mods of the region share one.
    pub(crate) fn focus_handle(&mut self, cx: &App) -> gpui::FocusHandle {
        self.focus.get_or_insert_with(|| cx.focus_handle()).clone()
    }

    /// Takes what this state holds of the window: its pictures and its focus.
    /// It goes on without them when it is drawn again.
    pub(crate) fn hand_over(&mut self) -> Self {
        Self {
            pictures: std::mem::take(&mut self.pictures),
            focus: self.focus.take(),
            ..Self::default()
        }
    }

    /// Takes over the region from the mod that was in it.
    pub(crate) fn take_region(&mut self, before: &mut Self) {
        self.requested = before.requested;
        self.focus = before.focus.take();
        self.faded = before.faded;
        self.copy_on_select = before.copy_on_select;
        self.origin.clone_from(&before.origin);
        self.pointer = before.pointer;
        // The store goes over to the next scene and gives back its textures;
        // a mod that is not drawn holds none.
        std::mem::swap(&mut self.pictures, &mut before.pictures);
    }

    /// Takes the result of a background decode. Decodes can finish in any
    /// order, so a scene older than the drawn one is dropped. A refused
    /// publication is never drawn, not even in part.
    pub(crate) fn install(&mut self, result: Result<Scene>) {
        match result {
            Ok(scene) => self.replace(scene),
            Err(error) => {
                self.focused = None;
                let code = notice::code(&error);
                if !self.logged.contains(&code) {
                    self.logged.push(code);
                    crate::diagnostics::record(code);
                }
                self.error = Some(error);
            }
        }
    }

    fn replace(&mut self, scene: Scene) {
        let late = self
            .newest
            .as_ref()
            .is_some_and(|(source, generation, rev)| {
                *source == scene.source && (scene.generation, scene.pub_rev) < (*generation, *rev)
            });
        if late || self.retired.as_ref() == Some(&scene.source.boot) {
            return;
        }
        if let Some(drawn) = &self.scene {
            let restarted = drawn.source.boot != scene.source.boot;
            // Another generation's node indices mean other nodes.
            let same = scene::Same::new(drawn, &scene);
            let takes_keys = |&index: &usize| scene.node(index).is_some_and(SceneNode::takes_keys);
            self.focused = self
                .focused
                .and_then(|index| same.node(index))
                .filter(takes_keys);
            self.reports.carry(&same);
            if drawn.source != scene.source || drawn.generation != scene.generation {
                self.scroller.to_top();
            }
            // A selection holds while its text is the same one.
            if let Some(selection) = &self.selection
                && drawn.document(selection.node) != scene.document(selection.node)
            {
                self.selection = None;
            }
            if restarted {
                self.retired = Some(drawn.source.boot.clone());
                // The new boot never published these targets, nor the views
                // of the other spaces.
                self.events.drain();
                self.kept.clear();
                self.hidden = false;
            }
        }
        self.lists.keep(&scene);
        self.newest = Some((scene.source.clone(), scene.generation, scene.pub_rev));
        self.scene = Some(Arc::new(scene));
        self.carried = false;
        self.error = None;
    }

    /// Changes the selection in text `index`. Whether it changed.
    fn select(&mut self, scene: &Scene, index: usize, hit: TextHit) -> bool {
        let Some(view) = scene.node(index).and_then(|node| node.view.as_ref()) else {
            return false;
        };
        let before = self.selection;
        self.selection = Selection::after(before, index, &view.document, hit);
        if hit == TextHit::Release && view.copy_on_select && self.copy_on_select {
            self.copy(scene);
        }
        self.selection != before
    }

    /// The app leaves the front: a range still dragged goes, uncopied.
    pub(crate) fn end_unfinished_selection(&mut self) {
        self.selection = self.selection.filter(|selection| !selection.dragging);
    }

    /// Copies the selection. Whether there was one.
    fn copy(&mut self, scene: &Scene) -> bool {
        let selected = self.selection.filter(|selection| !selection.is_empty());
        let text = selected.and_then(|selection| {
            let document = scene.document(selection.node)?;
            Some(selection.text(document))
        });
        let copies = text.is_some();
        self.copied = text.or(self.copied.take());
        copies
    }

    /// Whether the region takes no input: the drawn scene is not current.
    pub(crate) fn inert(&self) -> bool {
        self.faded || self.error.is_some()
    }

    /// The line drawn while the latest publication is refused.
    pub(crate) fn notice(&self) -> Option<String> {
        let name = self.scene.as_ref().and_then(|scene| scene.source.name());
        // One refused at first has only its ID, as in the Mods list.
        Some(notice::words(name.or(Some(&self.id)), self.error.as_ref()?))
    }

    /// Routes one hit from the drawn region. Returns whether a tap or key was
    /// queued for the runner, or the region has to be drawn again.
    pub(crate) fn hit(&mut self, hit: Hit) -> bool {
        if let Hit::Pointer(now) = hit {
            let before = std::mem::replace(&mut self.pointer, now);
            return before != now;
        }
        if self.inert() {
            return false;
        }
        let Some(scene) = self.scene.clone() else {
            return false;
        };
        match hit {
            Hit::Text(index, hit) => self.select(&scene, index, hit),
            // The owner of the region opens it.
            Hit::Link(..) | Hit::Pointer(_) => false,
            Hit::Resized => true,
            Hit::Hover(index, over) => {
                let callback = scene.node(index).and_then(|node| node.hover);
                if let Some(callback) = callback {
                    let kind = EventKind::Hover(over);
                    self.queue(ModEvent::new(&scene, index, callback, kind, None));
                }
                false
            }
            Hit::Size(index, width, height) => {
                if let Some(callback) = scene.node(index).and_then(|node| node.size) {
                    self.report(index, callback, EventKind::Size { width, height });
                }
                false
            }
            Hit::Layout(index, layout) => {
                if let Some(callback) = scene.node(index).and_then(|node| node.layout) {
                    self.report(index, callback, EventKind::Layout(layout));
                }
                false
            }
            Hit::Scroll(index, x, y) => {
                self.report(index, 0, EventKind::Scroll { x, y });
                false
            }
            Hit::Key(key) if key == COPY && self.copy(&scene) => true,
            Hit::Tap(index) => {
                let Some(node) = scene.node(index) else {
                    return false;
                };
                let before = (self.selection.take(), self.focused);
                if node.takes_keys() {
                    self.focused = Some(index);
                }
                let Some(callback) = node.click else {
                    // The caret or the selection may have moved.
                    return before != (None, self.focused);
                };
                self.queue(ModEvent::new(
                    &scene,
                    index,
                    callback,
                    EventKind::Click,
                    None,
                ))
            }
            Hit::Key(key) => {
                let Some(index) = self.focused else {
                    return false;
                };
                let Some(callback) = scene.node(index).and_then(|n| n.key) else {
                    return false;
                };
                self.queue(ModEvent::new(
                    &scene,
                    index,
                    callback,
                    EventKind::Key,
                    Some(key),
                ))
            }
        }
    }
}

#[cfg(test)]
#[path = "mod_view/scene_tests.rs"]
mod scene_tests;

#[cfg(test)]
#[path = "mod_view/picture_tests.rs"]
#[allow(clippy::unwrap_used)]
mod picture_tests;

#[cfg(test)]
#[path = "mod_view/look_tests.rs"]
#[allow(clippy::unwrap_used)]
mod look_tests;

#[cfg(test)]
#[path = "mod_view/hostile_tests.rs"]
#[allow(clippy::unwrap_used)]
mod hostile_tests;

#[cfg(test)]
#[path = "mod_view/list_tests.rs"]
mod list_tests;

#[cfg(test)]
#[path = "mod_view/virtual_tests.rs"]
mod virtual_tests;

#[cfg(test)]
#[path = "mod_view/report_tests.rs"]
mod report_tests;

#[cfg(test)]
#[path = "mod_view/notice_tests.rs"]
mod notice_tests;

#[cfg(test)]
#[path = "mod_view/events_tests.rs"]
mod events_tests;

#[cfg(test)]
#[path = "mod_view/depth_tests.rs"]
mod depth_tests;

#[cfg(test)]
#[path = "mod_view/nesting_tests.rs"]
mod nesting_tests;

#[cfg(test)]
#[path = "mod_view/draw_tests.rs"]
mod draw_tests;

#[cfg(test)]
#[path = "mod_view/motion_tests.rs"]
mod motion_tests;

#[cfg(test)]
#[path = "mod_view/playing_tests.rs"]
mod playing_tests;

#[cfg(test)]
#[path = "mod_view/text_view_tests.rs"]
mod text_view_tests;

#[cfg(test)]
#[path = "mod_view/field_tests.rs"]
mod field_tests;

#[cfg(test)]
#[path = "mod_view/text_tests.rs"]
mod text_tests;

#[cfg(test)]
#[path = "mod_view/unseen_tests.rs"]
mod unseen_tests;

#[cfg(test)]
#[path = "mod_view/bench_tests.rs"]
mod bench_tests;
