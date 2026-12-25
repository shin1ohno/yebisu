//! How tall each node of a scene is, so that a region taller than its place
//! scrolls and builds only the rows in sight (issue 512: a panel with a
//! thousand rows). A height comes from the scene's own styles; text without
//! one is measured where it was drawn, for the next draw.
use super::{
    Kind, Scene,
    draw::Room,
    scene::{SceneNode, Source},
};
use crate::shell::scroll_indicator::ScrollIndicator;
use gpui::{IntoElement, Styled, canvas};
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

/// The region a scene is drawn in, in points.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Region {
    pub(crate) width: f32,
    pub(crate) height: f32,
}

/// The scene and width that texts were measured for.
type Key = (Source, u64, u64, u32);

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
            region.width.to_bits(),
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

    /// A child of text `index` that notes how tall the text is, and draws
    /// the region again: only then is its whole height known.
    pub(super) fn measure(&self, index: usize) -> impl IntoElement + use<> {
        let measured = self.measured.clone();
        canvas(
            move |bounds, window, _| {
                let texts = &mut measured.borrow_mut().texts;
                if texts.is_empty() {
                    window.on_next_frame(|window, _| window.refresh());
                }
                texts.insert(index, f32::from(bounds.size.height));
            },
            |_, (), _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }
}

/// Whether `node`'s height is only known from its drawn text.
pub(super) fn is_text(node: &SceneNode) -> bool {
    node.style.height.is_none() && node.text.is_some()
}

fn height(
    scene: &Scene,
    index: usize,
    room: Room,
    texts: &BTreeMap<usize, f32>,
    heights: &mut [Option<f32>],
) -> Option<f32> {
    let node = scene.node(index)?;
    if let Some(list) = &node.list {
        // It scrolls its rows itself, in a height that they do not set.
        let own = Some(list.height_in(&node.style, room));
        if let Some(slot) = heights.get_mut(index) {
            *slot = own;
        }
        return own;
    }
    let mut stacked = Some(0.);
    let mut tallest = Some(0_f32);
    for &child in &node.children {
        let child = height(scene, child, room.inside(node), texts, heights);
        stacked = stacked.zip(child).map(|(all, child)| all + child);
        tallest = tallest.zip(child).map(|(most, child)| most.max(child));
    }
    let style = &node.style;
    let gaps = match node.kind {
        Kind::Column => style.gap * node.children.len().saturating_sub(1) as f32,
        _ => 0.,
    };
    let own = if is_text(node) {
        texts.get(&index).copied()
    } else {
        style.height.or_else(|| {
            let content = match node.kind {
                Kind::Row => tallest,
                _ => stacked.map(|all| all + gaps),
            };
            content.map(|content| content + 2. * style.padding)
        })
    };
    if let Some(slot) = heights.get_mut(index) {
        *slot = own;
    }
    own
}
