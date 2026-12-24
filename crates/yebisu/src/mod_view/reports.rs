//! What the runner was last told of each node's size, scroll offset and text
//! layout, and of the region's visibility, so that a redraw tells nothing.
use super::{
    EventKind, ModEvent, ModViewState,
    events::{Origin, State},
    scene::Same,
};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Clone, Debug, Default)]
pub(super) struct Reports(BTreeMap<(usize, State), EventKind>);

impl Reports {
    /// Moves what was told of the old scene's nodes to the same nodes of
    /// the new one; a node that is new is told of again.
    pub(super) fn carry(&mut self, same: &Same<'_>) {
        let told = std::mem::take(&mut self.0);
        self.0 = told
            .into_iter()
            .filter_map(|((node, state), kind)| Some(((same.node(node)?, state), kind)))
            .collect();
    }
}

impl ModViewState {
    /// Tells the runner a state of node `target`, once per change. What the
    /// full queue did not take is told at the next draw.
    pub(super) fn report(&mut self, target: usize, callback: u64, kind: EventKind) {
        let (Some(scene), Some(state)) = (self.scene.clone(), kind.state()) else {
            return;
        };
        // The runner published where a list starts.
        let list = scene.node(target).and_then(|node| node.list.as_ref());
        let start = list.map(|list| EventKind::Scroll {
            x: list.start.0,
            y: list.start.1,
        });
        let told = self.reports.0.get(&(target, state));
        let told = told.or(start.as_ref().filter(|_| state == State::Scroll));
        if self.inert() || told.is_some_and(|told| kind.repeats(*told)) {
            return;
        }
        let event = ModEvent::new(&scene, target, callback, kind, None);
        if self.queue(event) {
            self.reports.0.insert((target, state), kind);
        }
    }

    /// Tells the runner whether the person sees the region. A mod starts as
    /// seen, so one that is drawn at once is told nothing.
    pub(crate) fn show(&mut self, visible: bool) {
        let Some(scene) = self.scene.clone() else {
            return;
        };
        if self.hidden != visible {
            return;
        }
        let kind = EventKind::Visible(visible);
        if self.queue(ModEvent::new(&scene, scene.root, 0, kind, None)) {
            self.hidden = !visible;
        }
    }

    /// Queues one of the mod's own default keys by its name.
    pub(crate) fn command(&mut self, name: &str) -> bool {
        let Some(scene) = self.scene.clone().filter(|_| !self.inert()) else {
            return false;
        };
        let name = Some(name.to_owned());
        self.queue(ModEvent::new(
            &scene,
            scene.root,
            0,
            EventKind::Command,
            name,
        ))
    }

    pub(super) fn queue(&mut self, mut event: ModEvent) -> bool {
        event.origin.clone_from(&self.origin);
        self.events.push(event)
    }

    /// The terminal the person is on, for the events from now on.
    pub(crate) fn seen_from(&mut self, origin: Origin) {
        if self.origin.as_deref() != Some(&origin) {
            self.origin = Some(Arc::new(origin));
        }
    }
}
