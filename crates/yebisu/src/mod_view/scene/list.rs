//! What a list's manifest says of its rows. A lazy list knows its size
//! without its rows, so it is drawn at a definite height even where nothing
//! around it has one.
use super::{field::Entities, style::points};
use crate::{
    mod_view::{Error, Result, Style, draw::Room},
    shell::style::metric,
};
use yebisu_mod_wire as wire;

/// The tallest a list is drawn where nothing around it sets a height.
const OPEN_HEIGHT: f32 = 240.;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct List {
    /// The list's ID, the same in every publication of the copy.
    pub(crate) id: String,
    /// The height of all rows, published or not.
    content: f32,
    /// Each row's height, where the manifest fixes them (`VirtualList`).
    heights: Vec<f32>,
    /// The likely height of a row whose height it does not fix.
    estimate: f32,
    /// The rows the manifest counts.
    counted: usize,
    /// The rows the publication carries.
    pub(crate) sent: usize,
    /// Rows the manifest counts and the publication does not carry.
    pub(crate) unsent: usize,
    /// The offset the runner last had.
    pub(crate) start: (f32, f32),
    pub(crate) request: Option<ScrollRequest>,
    /// The runner wants to know the offset.
    pub(crate) follows: bool,
}

/// The runner asks for the top of a row at the top of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ScrollRequest {
    pub(crate) id: String,
    pub(crate) row: usize,
}

impl List {
    pub(super) fn of(
        node: &wire::Node,
        generation: wire::Counter,
        manifests: &[wire::ListManifest],
        entities: &Entities<'_>,
    ) -> Result<Self> {
        // The receiver checked that the manifest exists.
        let manifest = manifests
            .iter()
            .find(|m| {
                m.handler_generation == generation && Some(&m.list_id) == node.list_id.as_ref()
            })
            .ok_or(Error::UnsupportedComponent(node.component))?;
        let sent = node.children.len();
        let (heights, estimate, counted) = match &manifest.sizes_or_estimate {
            wire::ListSizes::Sizes(sizes) => {
                let heights: Vec<f32> = sizes.iter().copied().map(points).collect();
                let counted = heights.iter().sum();
                (heights, metric::TOUCH, counted)
            }
            wire::ListSizes::Estimate(row) => {
                let row = points(*row);
                (Vec::new(), row, row * manifest.item_count as f32)
            }
        };
        let uncounted = sent.saturating_sub(manifest.item_count);
        let entity = node.entity.as_ref().and_then(|e| entities.get(&e.id));
        let (start, request) = match entity.map(|entity| &entity.state) {
            Some(wire::EntityState::VirtualScroll {
                offset, request, ..
            }) => (
                (points(offset.x.max(0.)), points(offset.y.max(0.))),
                request.as_ref().map(|request| ScrollRequest {
                    id: request.id.clone(),
                    row: request.index,
                }),
            ),
            _ => Default::default(),
        };
        Ok(Self {
            id: manifest.list_id.clone(),
            content: counted + metric::TOUCH * uncounted as f32,
            heights,
            estimate,
            counted: manifest.item_count,
            sent,
            unsent: manifest.item_count.saturating_sub(sent),
            start,
            request,
            follows: entity.is_some_and(|entity| {
                let events = &entity.subscriptions.events;
                events.contains(&wire::SubscriptionEvent::Scroll)
            }),
        })
    }

    /// `sent` other rows are drawn than the manifest's (`depth.rs`): each is
    /// as high as its own content, and no row it can name is there.
    pub(in crate::mod_view) fn other_rows(&mut self, sent: usize) {
        self.heights.clear();
        (self.sent, self.counted) = (sent, sent + self.unsent);
        self.content = self.estimate * self.counted as f32;
        self.request = None;
    }

    /// Every row, published or not.
    pub(crate) fn rows(&self) -> usize {
        self.counted.max(self.sent)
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

    /// The likely height of a row whose height is not fixed.
    pub(crate) fn estimate(&self, position: usize) -> f32 {
        if position < self.counted {
            self.estimate
        } else {
            metric::TOUCH
        }
    }
}
