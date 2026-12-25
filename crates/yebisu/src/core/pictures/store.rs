//! One screen's images and where they are placed, as the Kitty protocol keeps
//! them: the main and the alternate screen each have their own. Positions are
//! not kept here; a placement names the marks its rows carry (`marks.rs`).
use super::{
    MAX_ANCHORS, MAX_IMAGES, MAX_PLACEMENTS, MAX_TERMINAL_BYTES,
    command::{Command, Refusal},
    decode::{Outcome, Picture},
};
use std::{collections::HashMap, sync::Arc};

/// Where the marks are: (column, row) by number.
pub(super) type Marks = HashMap<u32, (i32, i32)>;

#[derive(Debug)]
pub(super) struct Image {
    /// This app's own name for it; never used twice.
    pub(super) key: u64,
    /// The program's id, or 0 for an image it cannot name.
    pub(super) id: u32,
    pub(super) number: u32,
    pub(super) size: (u32, u32),
    pub(super) ready: Option<Arc<Picture>>,
    /// The decode it waits for.
    pub(super) job: Option<u64>,
    /// The decode of the image it replaced, while that still runs.
    pub(super) older: Option<u64>,
    /// What to show until its own picture is ready, and for good when that
    /// cannot be read: the image it replaced.
    pub(super) previous: Option<Arc<Picture>>,
    pub(super) used: u64,
}

impl Image {
    fn bytes(&self) -> usize {
        let held = |picture: &Option<Arc<Picture>>| {
            picture.as_ref().map_or(0, |picture| picture.image.bytes())
        };
        let own = if self.ready.is_some() {
            held(&self.ready)
        } else {
            self.size.0 as usize * self.size.1 as usize * 4
        };
        own + held(&self.previous)
    }
}

/// The mark of one row of a placement, and how far right of it the picture
/// begins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Anchor {
    pub(super) mark: u32,
    pub(super) right: u16,
}

#[derive(Clone, Debug)]
pub(super) struct Placement {
    pub(super) key: u64,
    pub(super) image: u64,
    pub(super) id: u32,
    /// One per row from the top; empty for a placeholder placement.
    pub(super) anchors: Vec<Anchor>,
    /// The cells it covers.
    pub(super) cells: (u32, u32),
    /// The picture's own size and its place in the first cell, in cells.
    pub(super) extent: (f32, f32),
    pub(super) offset: (f32, f32),
    /// The part of the image shown, in its pixels.
    pub(super) source: [u32; 4],
    pub(super) z: i32,
    /// Drawn where the program prints placeholders.
    pub(super) holders: bool,
    pub(super) used: u64,
}

impl Placement {
    /// The cell its top left corner is in, from any of its rows still known.
    pub(super) fn corner(&self, marks: &Marks) -> Option<(i32, i32)> {
        self.anchors.iter().zip(0..).find_map(|(anchor, below)| {
            let (column, row) = marks.get(&anchor.mark)?;
            Some((column + i32::from(anchor.right), row - below))
        })
    }

    fn same_place(&self, other: &Self) -> bool {
        self.image == other.image
            && self.id == other.id
            && (self.id != 0
                || (self.anchors == other.anchors
                    && self.source == other.source
                    && self.extent == other.extent
                    && self.offset == other.offset
                    && self.z == other.z))
    }
}

/// Whether the span of `length` cells from `start` has cell `at`.
fn spans(start: i32, length: u32, at: i32) -> bool {
    at >= start && i64::from(at) < i64::from(start) + i64::from(length)
}

/// What a delete can ask of the screen.
pub(super) struct Shown<'a> {
    pub(super) marks: &'a Marks,
    /// The cursor's (column, row), from 0.
    pub(super) cursor: (i32, i32),
    pub(super) size: (u16, u16),
}

#[derive(Debug, Default)]
pub(super) struct Store {
    pub(super) images: Vec<Image>,
    pub(super) placements: Vec<Placement>,
}

impl Store {
    /// The image a command names: by id, or the newest with its number.
    pub(super) fn named(&self, command: &Command) -> Option<&Image> {
        if command.id != 0 {
            return self.images.iter().find(|image| image.id == command.id);
        }
        self.images
            .iter()
            .rev()
            .find(|image| command.number != 0 && image.number == command.number)
    }

    pub(super) fn image(&self, key: u64) -> Option<&Image> {
        self.images.iter().find(|image| image.key == key)
    }

    /// An id no image has, for one the program gave only a number.
    pub(super) fn free_id(&self) -> u32 {
        (1..)
            .find(|id| self.images.iter().all(|image| image.id != *id))
            .unwrap_or(1)
    }

    /// Adds an image. One of the same id goes with its placements; its
    /// picture stays with the new one until that is ready. Returns the
    /// decodes the old image still waited for: its own and an older one.
    pub(super) fn insert(
        &mut self,
        mut image: Image,
    ) -> Result<(Option<u64>, Option<u64>), Refusal> {
        let old = (image.id != 0)
            .then(|| self.images.iter().position(|old| old.id == image.id))
            .flatten()
            .map(|at| self.images.remove(at));
        let mut replaced = (None, None);
        if let Some(old) = old {
            self.placements
                .retain(|placement| placement.image != old.key);
            image.previous = old.ready.or(old.previous);
            image.older = old.job.or(old.older);
            replaced = (old.job, old.older);
        }
        let bytes = image.bytes();
        if bytes > MAX_TERMINAL_BYTES {
            return Err(Refusal::Big);
        }
        while self.images.len() >= MAX_IMAGES || self.bytes() + bytes > MAX_TERMINAL_BYTES {
            if self.evict().is_none() {
                return Err(Refusal::Full);
            }
        }
        self.images.push(image);
        Ok(replaced)
    }

    fn bytes(&self) -> usize {
        self.images.iter().map(Image::bytes).sum()
    }

    /// Drops the image longest unused, one without a placement first, and
    /// says how many bytes it had. `None` when there is none.
    pub(super) fn evict(&mut self) -> Option<usize> {
        let oldest = self
            .images
            .iter()
            .min_by_key(|image| {
                let placed = self.placements.iter().any(|p| p.image == image.key);
                (placed, image.used)
            })
            .map(|image| (image.key, image.bytes()));
        let (key, bytes) = oldest?;
        self.remove(key);
        Some(bytes)
    }

    fn remove(&mut self, key: u64) {
        self.images.retain(|image| image.key != key);
        self.placements.retain(|placement| placement.image != key);
    }

    pub(super) fn place(&mut self, placement: Placement) {
        self.placements.retain(|old| !old.same_place(&placement));
        let mut anchors = placement.anchors.len();
        anchors += self
            .placements
            .iter()
            .map(|p| p.anchors.len())
            .sum::<usize>();
        while (self.placements.len() >= MAX_PLACEMENTS || anchors > MAX_ANCHORS)
            && let Some(at) = (0..self.placements.len()).min_by_key(|at| self.placements[*at].used)
        {
            anchors -= self.placements.remove(at).anchors.len();
        }
        self.placements.push(placement);
    }

    /// Applies a finished decode; whether an image here waited for it.
    pub(super) fn finish(&mut self, job: u64, outcome: &Outcome) -> bool {
        let Some(at) = self
            .images
            .iter()
            .position(|image| image.job == Some(job) || image.older == Some(job))
        else {
            return false;
        };
        let image = &mut self.images[at];
        if image.older == Some(job) {
            // A picture that was replaced while it was read: newer than what
            // is shown, so frames that come faster than they are read still
            // move.
            image.older = None;
            if image.ready.is_none()
                && let Ok(picture) = outcome
            {
                image.previous = Some(picture.clone());
            }
            return true;
        }
        image.job = None;
        match outcome {
            Ok(picture) => {
                image.ready = Some(picture.clone());
                image.previous = None;
            }
            // A failed update leaves the picture that was there.
            Err(_) => match image.previous.take() {
                Some(previous) => image.ready = Some(previous),
                None => {
                    let key = image.key;
                    self.remove(key);
                }
            },
        }
        true
    }

    /// The decodes the images here wait for.
    pub(super) fn jobs(&self) -> impl Iterator<Item = u64> {
        self.images
            .iter()
            .flat_map(|image| [image.job, image.older])
            .flatten()
    }

    /// Whether the delete `what` needs to know where pictures are.
    pub(super) fn asks_places(what: u8) -> bool {
        matches!(
            what.to_ascii_lowercase(),
            b'a' | b'c' | b'p' | b'q' | b'x' | b'y'
        )
    }

    /// A delete command. A capital letter also frees images left without a
    /// placement; one the program cannot name goes with its last placement.
    pub(super) fn delete(&mut self, command: &Command, shown: &Shown<'_>) {
        let what = command.delete.to_ascii_lowercase();
        let frees = command.delete.is_ascii_uppercase();
        let named = matches!(what, b'i' | b'n');
        let image = self.named(command).map(|image| image.key);
        let [x, y, ..] = command.source;
        // Cells count from 1.
        let cell = |at: u32| i32::try_from(at).map_or(i32::MAX, |at| at - 1);
        let ids = |key: u64| self.image(key).map_or(0, |image| image.id);
        let on = |placement: &Placement, column: Option<i32>, row: Option<i32>| {
            placement.corner(shown.marks).is_some_and(|(left, top)| {
                column.is_none_or(|column| spans(left, placement.cells.0, column))
                    && row.is_none_or(|row| spans(top, placement.cells.1, row))
            })
        };
        let visible = |placement: &Placement| {
            placement.corner(shown.marks).is_some_and(|(left, top)| {
                left < i32::from(shown.size.0)
                    && top < i32::from(shown.size.1)
                    && i64::from(top) + i64::from(placement.cells.1) > 0
            })
        };
        let goes = |placement: &Placement| match what {
            b'a' => visible(placement),
            b'i' if command.id == 0 => false,
            b'i' | b'n' => {
                Some(placement.image) == image
                    && (command.placement == 0 || placement.id == command.placement)
            }
            b'c' => on(placement, Some(shown.cursor.0), Some(shown.cursor.1)),
            b'p' => on(placement, Some(cell(x)), Some(cell(y))),
            b'q' => placement.z == command.z && on(placement, Some(cell(x)), Some(cell(y))),
            b'x' => on(placement, Some(cell(x)), None),
            b'y' => on(placement, None, Some(cell(y))),
            b'z' => placement.z == command.z && !placement.holders,
            b'r' => (x..=y).contains(&ids(placement.image)),
            _ => false,
        };
        let gone: Vec<(u64, u64)> = self
            .placements
            .iter()
            .filter(|placement| goes(placement))
            .map(|placement| (placement.key, placement.image))
            .collect();
        let mut touched: Vec<u64> = gone.iter().map(|(_, image)| *image).collect();
        if frees && named && command.placement == 0 {
            touched.extend(image);
        }
        if frees && what == b'r' {
            let in_range = self
                .images
                .iter()
                .filter(|image| image.id != 0 && (x..=y).contains(&image.id));
            touched.extend(in_range.map(|image| image.key));
        }
        self.placements
            .retain(|placement| gone.iter().all(|(key, _)| *key != placement.key));
        let placements = &self.placements;
        self.images.retain(|image| {
            let nameless = image.id == 0;
            !touched.contains(&image.key)
                || !(frees || nameless)
                || placements.iter().any(|p| p.image == image.key)
        });
    }
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
