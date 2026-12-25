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
mod fixtures;
mod heights;
mod motion;
mod notice;
mod picture;
mod scene;
mod tables;

pub(crate) use draw::{Hit, Route, slot};
pub(crate) use events::{EventKind, EventQueue, ModEvent};
pub(crate) use fixtures::Fixture;
pub(crate) use heights::{Region, Scroller};
pub(crate) use notice::CODES;
#[cfg(test)]
pub(crate) use scene::DECODED;
pub(crate) use scene::{Kind, Scene, SceneNode, Style};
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
    #[error("picture: {0}")]
    Picture(String),
    #[error("unknown mod fixture {0}")]
    UnknownFixture(String),
}
pub(crate) type Result<T> = std::result::Result<T, Error>;

/// What the shell keeps for one mod region.
#[derive(Debug, Default)]
pub(crate) struct ModViewState {
    /// The latest scene that could be drawn; a newer one replaces it whole.
    pub(crate) scene: Option<Arc<Scene>>,
    /// Pictures of scenes that went, to be taken from the window's atlas.
    pub(crate) gone: Vec<Arc<gpui::RenderImage>>,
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
    /// The runner's boot before the drawn one: it never publishes again.
    retired: Option<wire::Id128>,
    /// The refusals already in the diagnostics log, at most one per code.
    logged: Vec<&'static str>,
    /// How far the region is scrolled.
    pub(crate) scroller: Scroller,
}

impl ModViewState {
    /// Takes the result of a background decode. Decodes can finish in any
    /// order, so a scene older than the drawn one is dropped. A refused
    /// publication is never drawn, not even in part.
    pub(crate) fn install(&mut self, result: Result<Scene>) {
        let before = self.scene.clone();
        self.take(result);
        let (Some(before), after) = (before, self.scene.as_ref()) else {
            return;
        };
        let kept = |picture: &picture::Picture| {
            after.is_some_and(|scene| scene.pictures.values().any(|p| p == picture))
        };
        let gone = before.pictures.values().filter(|picture| !kept(picture));
        self.gone.extend(gone.map(|picture| picture.image.clone()));
    }

    fn take(&mut self, result: Result<Scene>) {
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
                self.scroller.to_top();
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
        if self.inert() {
            return false;
        }
        let Some(scene) = self.scene.clone() else {
            return false;
        };
        match hit {
            Hit::Tap(index) => {
                let Some(node) = scene.node(index) else {
                    return false;
                };
                if node.key.is_some() {
                    self.focused = Some(index);
                }
                let Some(callback) = node.click else {
                    return false;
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
#[path = "mod_view/list_tests.rs"]
mod list_tests;

#[cfg(test)]
#[path = "mod_view/notice_tests.rs"]
mod notice_tests;

#[cfg(test)]
#[path = "mod_view/events_tests.rs"]
mod events_tests;

#[cfg(test)]
#[path = "mod_view/draw_tests.rs"]
mod draw_tests;

#[cfg(test)]
#[path = "mod_view/motion_tests.rs"]
mod motion_tests;

#[cfg(test)]
#[path = "mod_view/picture_tests.rs"]
mod picture_tests;

#[cfg(test)]
#[path = "mod_view/bench_tests.rs"]
mod bench_tests;
