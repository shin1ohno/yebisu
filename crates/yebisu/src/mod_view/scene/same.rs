//! Which node of a new publication is a node of the one before it.
//!
//! The runner gives every publication a new generation, and its indices mean
//! nothing in the next one. Only an entity (an input, a list) has an ID that
//! lasts. Any other node is the same while it is in the same place: the same
//! kinds of nodes around it, each with as many neighbours as before.
use super::{Scene, SceneNode};
use std::cell::OnceCell;

pub(crate) struct Same<'a> {
    old: &'a Scene,
    new: &'a Scene,
    /// The parent of each old node and its place among the children.
    parents: OnceCell<Vec<Option<(usize, usize)>>>,
}

impl<'a> Same<'a> {
    pub(crate) fn new(old: &'a Scene, new: &'a Scene) -> Self {
        Self {
            old,
            new,
            parents: OnceCell::new(),
        }
    }

    /// The index in the new scene of node `index` of the old one.
    pub(crate) fn node(&self, index: usize) -> Option<usize> {
        if self.old.source != self.new.source {
            return None;
        }
        if self.old.generation == self.new.generation {
            return self.new.node(index).map(|_| index);
        }
        let old = self.old.node(index)?;
        if let Some(entity) = &old.entity {
            let same = |node: &SceneNode| node.entity.as_ref() == Some(entity);
            return self.new.nodes.iter().position(same);
        }
        let parents = self.parents.get_or_init(|| parents(self.old));
        let mut places = Vec::new();
        let mut at = index;
        while at != self.old.root {
            let (parent, place) = (*parents.get(at)?)?;
            places.push(place);
            at = parent;
        }
        let (mut old, mut new) = (at, self.new.root);
        loop {
            let (before, after) = (self.old.node(old)?, self.new.node(new)?);
            if before.kind != after.kind || before.children.len() != after.children.len() {
                return None;
            }
            let Some(place) = places.pop() else {
                return after.entity.is_none().then_some(new);
            };
            old = *before.children.get(place)?;
            new = *after.children.get(place)?;
        }
    }
}

/// The first way to each node from the root. The receiver refused cycles.
fn parents(scene: &Scene) -> Vec<Option<(usize, usize)>> {
    let mut parents = vec![None; scene.nodes.len()];
    let mut next = vec![scene.root];
    while let Some(parent) = next.pop() {
        let children = scene.node(parent).map(|node| node.children.as_slice());
        for (place, &child) in children.unwrap_or_default().iter().enumerate() {
            if let Some(slot @ None) = parents.get_mut(child) {
                *slot = Some((parent, place));
                next.push(child);
            }
        }
    }
    parents
}
