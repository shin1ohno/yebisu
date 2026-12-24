//! What a list's manifest says of its rows. A lazy list knows its size
//! without its rows, so it is drawn at a definite height even where nothing
//! around it has one.
use super::style::points;
use crate::{
    mod_view::{Error, Result, Style, draw::Room},
    shell::style::metric,
};
use yebisu_mod_wire as wire;

/// The tallest a list is drawn where nothing around it sets a height.
const OPEN_HEIGHT: f32 = 240.;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct List {
    /// The height of all rows, published or not.
    content: f32,
    /// Each row's height, where the manifest fixes them (`VirtualList`).
    heights: Vec<f32>,
    /// Rows the manifest counts and the publication does not carry.
    pub(crate) unsent: usize,
}

impl List {
    pub(super) fn of(
        node: &wire::Node,
        generation: wire::Counter,
        manifests: &[wire::ListManifest],
    ) -> Result<Self> {
        // The receiver checked that the manifest exists.
        let manifest = manifests
            .iter()
            .find(|m| {
                m.handler_generation == generation && Some(&m.list_id) == node.list_id.as_ref()
            })
            .ok_or(Error::UnsupportedComponent(node.component))?;
        let sent = node.children.len();
        let (heights, counted) = match &manifest.sizes_or_estimate {
            wire::ListSizes::Sizes(sizes) => {
                let heights: Vec<f32> = sizes.iter().copied().map(points).collect();
                let counted = heights.iter().sum();
                (heights, counted)
            }
            wire::ListSizes::Estimate(row) => {
                (Vec::new(), points(*row) * manifest.item_count as f32)
            }
        };
        let uncounted = sent.saturating_sub(manifest.item_count);
        Ok(Self {
            content: counted + metric::TOUCH * uncounted as f32,
            heights,
            unsent: manifest.item_count.saturating_sub(sent),
        })
    }

    /// The height where nothing around the list sets one.
    pub(crate) fn open_height(&self) -> f32 {
        self.content.min(OPEN_HEIGHT)
    }

    /// The height its siblings must leave it.
    pub(crate) fn least_height(&self) -> f32 {
        self.content.min(metric::TOUCH)
    }

    /// The height counted for the list where the region's own is added up;
    /// one that fills its place may be drawn taller.
    pub(in crate::mod_view) fn height_in(&self, style: &Style, room: Room) -> f32 {
        if let Some(height) = style.height {
            height
        } else if room.gives_height(style) || room.takes_rest() {
            self.least_height()
        } else {
            self.open_height()
        }
    }

    /// The fixed height of the row at `position`.
    pub(crate) fn row_height(&self, position: usize) -> Option<f32> {
        self.heights.get(position).copied()
    }
}
