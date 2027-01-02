//! What one mod showed in each space, so that coming back draws it at once:
//! the same scene, the node with the keys, the scrolled region and lists.
use super::{Error, Lists, ModViewState, Scene, Scroller, Selection, reports::Reports};
use std::sync::Arc;

/// Views kept for the spaces the person is not in.
const KEPT: usize = 8;

/// A space of a host. A host that tells no space has one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Place {
    pub(crate) host: String,
    pub(crate) space: Option<String>,
}

#[derive(Debug)]
pub(super) struct View {
    place: Place,
    scene: Arc<Scene>,
    error: Option<Error>,
    focused: Option<usize>,
    selection: Option<Selection>,
    lists: Lists,
    scroller: Scroller,
    reports: Reports,
    carried: bool,
}

impl ModViewState {
    /// The place it is in has this name now.
    pub(crate) fn locate(&mut self, place: &Place) {
        self.place = Some(place.clone());
    }

    /// Whether the mod published the drawn view for the space it is in, and
    /// not for one the person was in before.
    pub(crate) fn is_of_here(&self) -> bool {
        !self.carried
    }

    /// Goes to `place`. Its own view comes back; a place that has none yet
    /// goes on with the view of the one before, which the same copy drew.
    /// The runner is told nothing: what it drew is still on the screen.
    pub(crate) fn enter(&mut self, place: &Place) {
        let Some(before) = self.place.replace(place.clone()) else {
            return;
        };
        if before == *place {
            return;
        }
        let back = self.kept.iter().position(|view| view.place == *place);
        let back = back.map(|index| self.kept.remove(index));
        let (lists, scroller) = (self.lists.fork(), self.scroller.fork());
        if let Some(scene) = self.scene.clone() {
            self.kept.push(View {
                place: before,
                scene,
                error: self.error.clone(),
                focused: self.focused.take(),
                selection: self.selection.take(),
                lists: std::mem::replace(&mut self.lists, lists),
                scroller: std::mem::replace(&mut self.scroller, scroller),
                reports: self.reports.clone(),
                carried: self.carried,
            });
            if self.kept.len() > KEPT {
                self.kept.remove(0);
            }
        }
        self.carried = true;
        if let Some(view) = back {
            self.scene = Some(view.scene);
            self.error = view.error;
            self.focused = view.focused;
            self.selection = view.selection;
            self.lists = view.lists;
            self.scroller = view.scroller;
            self.reports = view.reports;
            self.carried = view.carried;
        }
    }
}
