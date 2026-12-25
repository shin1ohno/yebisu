//! How tall each node of a scene is, so that a region taller than its place
//! scrolls and builds only the rows in sight (issue 512: a panel with a
//! thousand rows). A height comes from the scene's own styles; what has none
//! there, as text, is measured where it was drawn, for the next draw.
//!
//! What scrolls by itself, or cuts what does not fit it, takes the place it is
//! given: only as much as a list needs is counted for it.
use super::{
    Kind, Scene,
    draw::Room,
    scene::{SceneNode, Source},
};
use crate::shell::{
    scroll_indicator::ScrollIndicator,
    style::{metric, text::BASE},
    text_size,
};
use gpui::{App, Bounds, Pixels, Window};
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

/// The region a scene is drawn in, in points.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Region {
    pub(crate) width: f32,
    pub(crate) height: f32,
}

/// The scene, the region and the text size that texts were measured for.
type Key = (Source, u64, u64, [u32; 3]);

#[derive(Debug, Default)]
struct Measured {
    key: Option<Key>,
    texts: BTreeMap<usize, f32>,
    /// The scene's height when it was last known: an update whose texts are
    /// not measured yet keeps the scroll offset with it.
    whole: Option<f32>,
}

/// What a region keeps between draws: its scroll offset and its texts.
#[derive(Clone, Debug, Default)]
pub(crate) struct Scroller {
    pub(super) indicator: ScrollIndicator,
    measured: Rc<RefCell<Measured>>,
}

impl Scroller {
    /// The same place, which then changes on its own.
    pub(super) fn fork(&self) -> Self {
        let copy = Self::default();
        let offset = self.indicator.handle().offset();
        copy.indicator.handle().set_offset(offset);
        copy.measured.borrow_mut().whole = self.whole();
        copy
    }

    /// Another program's scene starts at its top.
    pub(super) fn to_top(&self) {
        self.indicator.handle().set_offset(Default::default());
        self.measured.borrow_mut().whole = None;
    }

    /// The height of every node of `scene`; `None` for one that holds a text
    /// not drawn yet.
    pub(super) fn heights(&self, scene: &Scene, region: Region) -> Vec<Option<f32>> {
        let mut measured = self.measured.borrow_mut();
        let key = (
            scene.source.clone(),
            scene.generation,
            scene.pub_rev,
            [
                region.width,
                region.height,
                f32::from(text_size::drawn(BASE)),
            ]
            .map(f32::to_bits),
        );
        if measured.key.as_ref() != Some(&key) {
            *measured = Measured {
                key: Some(key),
                texts: BTreeMap::new(),
                whole: measured.whole,
            };
        }
        let mut heights = vec![None; scene.nodes.len()];
        let texts = &measured.texts;
        let whole = height(scene, scene.root, Room::REGION, texts, &mut heights);
        measured.whole = whole.or(measured.whole);
        heights
    }

    /// The scene's height, or the last one while its texts are measured.
    pub(super) fn whole(&self) -> Option<f32> {
        self.measured.borrow().whole
    }

    /// Notes how tall each of `drawn` came out, a child's place in its parent
    /// and the node it is, and draws the region again: only then is its whole
    /// height known. For the parent, as a child of the node itself would
    /// change how far one that scrolls goes.
    pub(super) fn measure(
        &self,
        drawn: Vec<(usize, usize)>,
    ) -> impl Fn(Vec<Bounds<Pixels>>, &mut Window, &mut App) + use<> {
        let measured = self.measured.clone();
        move |bounds, window, _| {
            let texts = &mut measured.borrow_mut().texts;
            if texts.is_empty() {
                window.on_next_frame(|window, _| window.refresh());
            }
            for (place, node) in &drawn {
                if let Some(bounds) = bounds.get(*place) {
                    texts.insert(*node, f32::from(bounds.size.height));
                }
            }
        }
    }
}

/// Whether `node`'s height is only known once it was drawn.
pub(super) fn is_measured(node: &SceneNode) -> bool {
    let words = node.text.is_some() || node.view.is_some() || node.field.is_some();
    let drawn = matches!(
        node.kind,
        Kind::Image | Kind::Svg | Kind::Path | Kind::Unknown(_)
    );
    node.style.height.is_none() && (words || drawn)
}

/// Whether the node takes the place it is given here and shows the rest of
/// its content by itself, or not at all.
fn holds(node: &SceneNode, room: Room) -> bool {
    let style = &node.style;
    let given = room.gives_height(style) || room.takes_rest();
    style.height.is_none() && (style.scroll_y || style.clip) && given
}

fn height(
    scene: &Scene,
    index: usize,
    room: Room,
    texts: &BTreeMap<usize, f32>,
    heights: &mut [Option<f32>],
) -> Option<f32> {
    let node = scene.node(index)?;
    let own = own_height(scene, index, node, room, texts, heights);
    if let Some(slot) = heights.get_mut(index) {
        *slot = own;
    }
    own
}

fn own_height(
    scene: &Scene,
    index: usize,
    node: &SceneNode,
    room: Room,
    texts: &BTreeMap<usize, f32>,
    heights: &mut [Option<f32>],
) -> Option<f32> {
    if node.kind == Kind::HoverCard {
        // It is drawn as its trigger.
        return match node.trigger {
            Some(trigger) => height(scene, trigger, room, texts, heights),
            None => Some(0.),
        };
    }
    if let Some(list) = &node.list {
        // It scrolls its rows itself, in a height that they do not set.
        return Some(list.height_in(&node.style, room));
    }
    let mut stacked = Some(0.);
    let mut tallest = Some(0_f32);
    let mut placed = 0_usize;
    for &child in in_flow(scene, node) {
        placed += 1;
        let child = height(scene, child, room.inside(node), texts, heights);
        stacked = stacked.zip(child).map(|(all, child)| all + child);
        tallest = tallest.zip(child).map(|(most, child)| most.max(child));
    }
    let style = &node.style;
    let mut own = if is_measured(node) {
        texts.get(&index).copied()
    } else {
        style.height.or_else(|| {
            let gaps = match node.kind {
                Kind::Column => style.gap * placed.saturating_sub(1) as f32,
                _ => 0.,
            };
            let content = match node.kind {
                Kind::Row => tallest,
                _ => stacked.map(|all| all + gaps),
            };
            Some(content? + 2. * style.padding)
        })
    };
    if holds(node, room) {
        own = Some(own.unwrap_or(f32::MAX).min(metric::TOUCH));
    }
    own.map(|own| own.min(style.max_height.unwrap_or(f32::MAX)))
}

/// The children of `node` that take a place in it.
fn in_flow<'a>(scene: &'a Scene, node: &'a SceneNode) -> impl Iterator<Item = &'a usize> {
    let whole = !matches!(node.kind, Kind::Unknown(_));
    let placed = |child: &&usize| {
        let child = scene.node(**child);
        child.is_some_and(|child| !child.style.absolute)
    };
    node.children.iter().filter(move |_| whole).filter(placed)
}
