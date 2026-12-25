//! Option E (#238), E-1 spike: draw what `yebisu-mod-renderer` adopted into a
//! reserved layout region and route taps and keys back as event target IDs.
//!
//! The iPad never runs mod code. A runner on the host publishes element
//! descriptions; `CopyReceiver` (yebisu-modhost) validates and adopts them;
//! `scene` turns the adopted root view into the closed set of boxes this
//! prototype draws; `draw` makes GPUI elements of it; `events` queues the
//! taps and keys the runner receives back. Decoding runs on a background task
//! and the UI thread only swaps in the latest scene (AGENTS.md mailbox rule).
mod draw;
mod events;
pub(crate) mod fixtures;
mod markdown;
mod notice;
pub(crate) mod pictures;
mod scene;
mod selection;
mod tables;

pub(crate) use draw::{Hit, Route, deliver, slot};
pub(crate) use events::{EventKind, EventQueue, ModEvent};
pub(crate) use fixtures::Fixture;
#[cfg(test)]
pub(crate) use fixtures::Session;
pub(crate) use notice::CODES;
pub(crate) use scene::{Kind, ModWindow, Scene, SceneNode, Style, TextView};
pub(crate) use selection::{Selection, TextHit};
pub(crate) use tables::tables;

use std::sync::Arc;
use yebisu_mod_wire as wire;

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
}
pub(crate) type Result<T> = std::result::Result<T, Error>;

/// The key that copies a selection, as `Hit::Key` spells it.
const COPY: &str = "cmd-c";

/// What the shell keeps for one mod region.
#[derive(Debug, Default)]
pub(crate) struct ModViewState {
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
    pub(crate) pictures: pictures::Pictures,
}

impl ModViewState {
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
        if self.retired.as_ref() == Some(&scene.source.boot) {
            return;
        }
        if let Some(drawn) = &self.scene {
            if scene.precedes(drawn) {
                return;
            }
            let restarted = drawn.source.boot != scene.source.boot;
            // Another generation's or runner's node indices mean other nodes.
            if drawn.source != scene.source || drawn.generation != scene.generation {
                self.focused = None;
            }
            // A selection holds while its text is the same one.
            if let Some(selection) = &self.selection
                && drawn.document(selection.node) != scene.document(selection.node)
            {
                self.selection = None;
            }
            if restarted {
                self.retired = Some(drawn.source.boot.clone());
                // The new boot never published these targets.
                self.events.drain();
            }
        }
        self.scene = Some(Arc::new(scene));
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
        Some(notice::words(name, self.error.as_ref()?))
    }

    /// Routes one hit from the drawn region. Returns whether an event was
    /// queued for the runner.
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
            Hit::Link(_) | Hit::Pointer(_) => false,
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
                self.events.push(ModEvent::new(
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
                self.events.push(ModEvent::new(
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
#[path = "mod_view/list_tests.rs"]
mod list_tests;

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
#[path = "mod_view/draw_tests.rs"]
mod draw_tests;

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
#[path = "mod_view/bench_tests.rs"]
mod bench_tests;
