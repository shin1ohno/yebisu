//! Which pictures one screen shows, and where, from the marks and
//! placeholders its rows carry now.
use super::{
    MAX_ITEMS,
    decode::Picture,
    marks::Row,
    store::{Image, Marks, Placement, Store},
};
use sheprd_client::protocol::SurfaceRect;
use std::{collections::BTreeMap, sync::Arc};

/// One picture on a terminal's screen, in its cells; it can reach past every
/// edge.
#[derive(Clone, Debug)]
pub(crate) struct Item {
    pub(crate) picture: Arc<Picture>,
    pub(crate) left: f32,
    pub(crate) top: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
    /// The part of the image shown, in its pixels.
    pub(crate) source: [u32; 4],
    /// The cells it may paint; `None` for the whole screen.
    pub(crate) clip: Option<SurfaceRect>,
    pub(crate) z: i32,
    placement: u64,
}

impl PartialEq for Item {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.picture, &other.picture)
            && (self.left, self.top, self.width, self.height)
                == (other.left, other.top, other.width, other.height)
            && (self.source, self.clip, self.z, self.placement)
                == (other.source, other.clip, other.z, other.placement)
    }
}

impl Item {
    fn meets(&self, other: &Self) -> bool {
        self.left < other.left + other.width
            && other.left < self.left + self.width
            && self.top < other.top + other.height
            && other.top < self.top + self.height
    }
}

/// The marks of all rows, by number.
pub(super) fn marks(rows: &[Row]) -> Marks {
    rows.iter()
        .zip(0..)
        .flat_map(|(row, y)| {
            row.marks
                .iter()
                .map(move |(column, id)| (*id, (i32::from(*column), y)))
        })
        .collect()
}

/// The size `size` pixels take in `cells` cells of `cell` pixels, kept in
/// proportion and in the middle: (left, top, width, height) in cells.
fn fitted(size: (u32, u32), cells: (u32, u32), cell: (u32, u32)) -> (f32, f32, f32, f32) {
    let room = (
        (cells.0 * cell.0) as f32,
        (cells.1.saturating_mul(cell.1)) as f32,
    );
    let scale = (room.0 / size.0.max(1) as f32).min(room.1 / size.1.max(1) as f32);
    let (width, height) = (size.0 as f32 * scale, size.1 as f32 * scale);
    let (cell_width, cell_height) = (cell.0 as f32, cell.1 as f32);
    (
        (room.0 - width) / 2. / cell_width,
        (room.1 - height) / 2. / cell_height,
        width / cell_width,
        height / cell_height,
    )
}

/// A run of placeholder cells that show one picture at one place.
type Spot = (u32, i32, i32);

/// Joins the placeholder cells into pictures: the image, and the cell its
/// top left corner would be in, with the cells that show it.
fn spots(rows: &[Row]) -> BTreeMap<Spot, SurfaceRect> {
    let mut spots = BTreeMap::<Spot, SurfaceRect>::new();
    for (row, y) in rows.iter().zip(0_u16..) {
        let mut before: Option<(u16, u32, u32, u32, u32)> = None;
        for holder in &row.holders {
            // Numbers left out go on from the cell before, of one image.
            let goes_on = before.filter(|(column, image, ..)| {
                column + 1 == holder.column && *image == holder.image
            });
            let (at_row, at_col, high) = match (holder.row, holder.col, goes_on) {
                (None, _, Some((_, _, row, col, high))) => (row, col + 1, high),
                (Some(row), None, Some((_, _, old, col, high))) if row == old => {
                    (row, col + 1, high)
                }
                (Some(row), Some(col), Some((_, _, old, old_col, high)))
                    if row == old && col == old_col + 1 =>
                {
                    (row, col, holder.high.unwrap_or(high))
                }
                (row, col, _) => (row.unwrap_or(0), col.unwrap_or(0), holder.high.unwrap_or(0)),
            };
            before = Some((holder.column, holder.image, at_row, at_col, high));
            let image = holder.image | (high & 0xff) << 24;
            let left = i32::from(holder.column) - i32::try_from(at_col).unwrap_or(0);
            let top = i32::from(y) - i32::try_from(at_row).unwrap_or(0);
            let cell = SurfaceRect {
                x: holder.column,
                y,
                width: 1,
                height: 1,
            };
            spots
                .entry((image, left, top))
                .and_modify(|rect| *rect = around(*rect, cell))
                .or_insert(cell);
        }
    }
    spots
}

fn around(a: SurfaceRect, b: SurfaceRect) -> SurfaceRect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    SurfaceRect {
        x,
        y,
        width: (a.x + a.width).max(b.x + b.width) - x,
        height: (a.y + a.height).max(b.y + b.height) - y,
    }
}

/// An item for `placement`; the picture of `image`, or while that is not
/// ready the one that stood there: of the image it replaced, or in `shown`.
fn item(
    store: &Store,
    image: &Image,
    (placement, clip): (&Placement, Option<SurfaceRect>),
    (left, top, width, height): (f32, f32, f32, f32),
    shown: &[Item],
) -> Option<Item> {
    let new = |picture: &Arc<Picture>, source| Item {
        picture: picture.clone(),
        left,
        top,
        width,
        height,
        source,
        clip,
        z: placement.z,
        placement: placement.key,
    };
    if let Some(ready) = &image.ready {
        return Some(new(ready, placement.source));
    }
    if let Some(previous) = &image.previous {
        let (width, height) = previous.image.size();
        return Some(new(previous, [0, 0, width, height]));
    }
    let gone = |key: u64| {
        store
            .placements
            .iter()
            .all(|placement| placement.key != key)
    };
    let old = shown
        .iter()
        .find(|old| old.placement == placement.key)
        .or_else(|| {
            let at = new(&shown.first()?.picture, [0; 4]);
            shown
                .iter()
                .find(|old| gone(old.placement) && old.meets(&at))
        })?;
    Some(Item {
        left: left + old.left.fract(),
        top: top + old.top.fract(),
        placement: placement.key,
        ..old.clone()
    })
}

/// The pictures on the screen `rows`, in the order they were placed.
pub(super) fn items(
    store: &mut Store,
    rows: &[Row],
    screen: (u16, u16),
    cell: (u32, u32),
    shown: &[Item],
    now: u64,
) -> Vec<Item> {
    let (marks, spots) = (marks(rows), spots(rows));
    let mut items = Vec::new();
    let mut used = Vec::new();
    for (at, placement) in store.placements.iter().enumerate() {
        let Some(image) = store.image(placement.image) else {
            continue;
        };
        // Placeholders name an image only: its newest placement is theirs.
        let newer = |other: &Placement| other.holders && other.image == placement.image;
        if placement.holders && store.placements[at + 1..].iter().any(newer) {
            continue;
        }
        let room = MAX_ITEMS.saturating_sub(used.len());
        let used = &mut used;
        let mut show = |clip, at| {
            used.push((placement.key, image.key));
            items.extend(item(store, image, (placement, clip), at, shown));
        };
        if !placement.holders {
            let Some((left, top)) = placement.corner(&marks) else {
                continue;
            };
            let below = i64::from(top) + i64::from(placement.cells.1);
            if left >= i32::from(screen.0) || top >= i32::from(screen.1) || below <= 0 {
                continue;
            }
            let (left, top) = (
                left as f32 + placement.offset.0,
                top as f32 + placement.offset.1,
            );
            show(None, (left, top, placement.extent.0, placement.extent.1));
            continue;
        }
        let first = (image.id, i32::MIN, i32::MIN);
        let last = (image.id, i32::MAX, i32::MAX);
        for ((_, left, top), clip) in spots.range(first..=last).take(room) {
            let size = (placement.source[2], placement.source[3]);
            let (x, y, width, height) = fitted(size, placement.cells, cell);
            show(
                Some(*clip),
                (*left as f32 + x, *top as f32 + y, width, height),
            );
        }
    }
    for (placement, image) in used {
        for old in store.placements.iter_mut().filter(|p| p.key == placement) {
            old.used = now;
        }
        for old in store.images.iter_mut().filter(|i| i.key == image) {
            old.used = now;
        }
    }
    items
}
