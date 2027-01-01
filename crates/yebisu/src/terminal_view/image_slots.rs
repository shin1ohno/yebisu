//! What stands where a picture is being replaced.
//!
//! New bytes are decoded off the UI thread, so for a paint or more they have
//! no texture. Each placement therefore remembers the last picture it showed
//! and goes on showing that until the new one is ready, or for good when the
//! new one never will be. A placement that leaves the scene is forgotten.
use super::{
    Entry, ImageCache, ImageGeometry, ImageTarget, Lookup, PlacedImages, State, geometry, idle,
};
use gpui::{App, Bounds, Pixels, RenderImage, Window};
use sheprd_client::protocol::{
    SurfaceGraphicsPlacement, SurfaceGraphicsSource, SurfaceGraphicsTarget,
};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Instant,
};

/// The bytes of one picture and how the scene placed it.
struct Picture {
    serial: u64,
    placement: SurfaceGraphicsPlacement,
}

/// One placement of the last scene painted.
struct Slot {
    placement: SurfaceGraphicsPlacement,
    shown: Option<Picture>,
    /// Pictures placed since, oldest first, whose decodes still run: at most
    /// as many as may run at once. A program can replace each before it is
    /// ready, so they are shown as they land rather than only the newest.
    waiting: Vec<Picture>,
    /// The paint and the window frame that placed it last.
    used: Instant,
    frame: u64,
}

#[derive(Default)]
pub(super) struct Slots {
    boot: String,
    slots: Vec<Slot>,
}

/// The pane or popup a placement belongs to.
fn owner(source: &SurfaceGraphicsSource) -> (bool, &str) {
    match source {
        SurfaceGraphicsSource::Terminal {
            target: SurfaceGraphicsTarget::Popup { terminal_id },
            ..
        } => (true, terminal_id),
        SurfaceGraphicsSource::Terminal {
            target: SurfaceGraphicsTarget::Pane { pane_id },
            ..
        }
        | SurfaceGraphicsSource::PaneLayer { pane_id, .. } => (false, pane_id),
    }
}

/// What makes two placements of successive scenes the same one, best first.
#[derive(Clone, Copy)]
enum Same {
    /// The same image and placement, where it was.
    Unmoved,
    /// The same image and placement elsewhere.
    Moved,
    /// Another image where one was: a viewer deletes the old and sends anew.
    Replaced,
}

type Key<'a> = (
    Option<&'a SurfaceGraphicsSource>,
    (bool, &'a str),
    u32,
    Option<(u16, u16)>,
);

impl Same {
    fn key(self, placement: &SurfaceGraphicsPlacement) -> Key<'_> {
        let source = &placement.asset.source;
        let at = Some((placement.x, placement.y));
        let id = placement.logical_placement_id;
        match self {
            Self::Unmoved => (Some(source), owner(source), id, at),
            Self::Moved => (Some(source), owner(source), id, None),
            Self::Replaced => (None, owner(source), 0, at),
        }
    }
}

impl Slots {
    /// The pictures some placement of window frame `frame`, or of the one
    /// before for panes it has yet to come to, shows or waits for.
    pub(super) fn held(&self, frame: u64) -> HashSet<u64> {
        self.slots
            .iter()
            .filter(|slot| slot.frame + 1 >= frame)
            .flat_map(|slot| slot.shown.iter().chain(&slot.waiting))
            .map(|picture| picture.serial)
            .collect()
    }

    /// Forgets the placements of panes and popups that are no longer drawn,
    /// when their textures have gone too.
    pub(super) fn forget_idle(&mut self, now: Instant, frame: u64) {
        self.slots
            .retain(|slot| !idle(slot.used, slot.frame, now, frame));
    }

    /// Takes the slots of `target`, each paired with its placement in
    /// `scene`. Those of placements no longer there are dropped.
    fn pair(
        &mut self,
        target: ImageTarget<'_>,
        scene: &[&SurfaceGraphicsPlacement],
    ) -> Vec<Option<Slot>> {
        let (mut old, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.slots)
            .into_iter()
            .partition(|slot| target.places(&slot.placement.asset.source));
        self.slots = kept;
        let mut paired = scene.iter().map(|_| None).collect::<Vec<Option<Slot>>>();
        for same in [Same::Unmoved, Same::Moved, Same::Replaced] {
            if old.is_empty() {
                break;
            }
            let mut unpaired: HashMap<Key<'_>, Vec<usize>> = HashMap::new();
            for (index, placement) in scene.iter().enumerate().rev() {
                if paired[index].is_none() {
                    unpaired.entry(same.key(placement)).or_default().push(index);
                }
            }
            let matches = old
                .iter()
                .map(|slot| unpaired.get_mut(&same.key(&slot.placement))?.pop())
                .collect::<Vec<_>>();
            let mut rest = Vec::new();
            for (slot, index) in old.into_iter().zip(matches) {
                match index {
                    Some(index) => paired[index] = Some(slot),
                    None => rest.push(slot),
                }
            }
            old = rest;
        }
        paired
    }
}

/// Whether `new` stands for the picture `old` showed even if it never comes.
/// Another image in the same cells does not: a viewer would go on showing the
/// picture before the one it names.
fn updates(new: &SurfaceGraphicsPlacement, old: &SurfaceGraphicsPlacement) -> bool {
    let place = |p: &SurfaceGraphicsPlacement| (p.x, p.y, p.cols, p.rows);
    new.asset.source == old.asset.source
        && (new.logical_placement_id == old.logical_placement_id || place(new) == place(old))
}

impl ImageCache {
    /// Pictures of another server run are never shown for this one's.
    pub(crate) fn set_boot(&mut self, boot: &str) {
        if self.slots.boot != boot {
            self.slots.slots.clear();
            boot.clone_into(&mut self.slots.boot);
        }
    }

    /// Resolves the textures and geometry for one frame's placements,
    /// starting background decodes for images not yet decoded. A placement
    /// whose texture is not ready keeps its last picture, if it had one; a
    /// finished decode refreshes the window.
    pub(crate) fn prepare(
        &mut self,
        images: PlacedImages<'_>,
        origin: gpui::Point<Pixels>,
        cell: (f32, f32),
        grid: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<(i32, ImageGeometry, Arc<RenderImage>)> {
        self.release_idle(window);
        let now = Instant::now();
        let scene = images.placed().collect::<Vec<_>>();
        let paired = self.slots.pair(images.target, &scene);
        let mut placed = Vec::new();
        for (placement, slot) in scene.into_iter().zip(paired) {
            let mut slot = slot.unwrap_or_else(|| Slot {
                placement: placement.clone(),
                shown: None,
                waiting: Vec::new(),
                used: now,
                frame: self.frame,
            });
            slot.placement.clone_from(placement);
            (slot.used, slot.frame) = (now, self.frame);
            // On the device's pixels, as the backgrounds beside it.
            let on_grid = |placement: &SurfaceGraphicsPlacement| {
                geometry(placement, origin, cell, grid, |at| {
                    window.pixel_snap_point(at)
                })
            };
            if let Some(at) = on_grid(placement) {
                let image = images.images.get(&placement.asset);
                let replaces = slot
                    .shown
                    .as_ref()
                    .is_some_and(|old| self.ready(old.serial).is_some());
                let lookup = image.map(|image| self.lookup_for(image.serial(), now, replaces));
                if let (Some(image), Some(Lookup::Decode)) = (image, &lookup) {
                    if let Some(entry) = self.entries.get_mut(&image.serial()) {
                        entry.key = Some(placement.asset.clone());
                    }
                    self.spawn(image, &placement.asset, window, cx);
                }
                let serial = image.map(sheprd_client::SurfaceImage::serial);
                if let (Some(serial), Some(Lookup::Ready(texture))) = (serial, lookup) {
                    slot.waiting.clear();
                    slot.shown = Some(Picture {
                        serial,
                        placement: placement.clone(),
                    });
                    placed.push((placement.z, at, texture));
                } else if let Some((old, texture)) = self.last(&mut slot, serial, now)
                    && let Some(at) = on_grid(&old)
                {
                    placed.push((placement.z, at, texture));
                }
            }
            self.slots.slots.push(slot);
        }
        for ready in images.ready() {
            if let Some(at) = ready.geometry(origin, cell, grid) {
                placed.push((ready.z, at, self.own(&ready.image, now)));
            }
        }
        for texture in self.release_left(images.images) {
            let _ = window.drop_image(texture);
        }
        // Lower z paints first; equal z keeps the scene's order.
        placed.sort_by_key(|(z, ..)| *z);
        placed
    }

    /// The newest picture of `slot` that is ready, placed where the one it
    /// waits for, `serial`, will be.
    fn last(
        &mut self,
        slot: &mut Slot,
        serial: Option<u64>,
        now: Instant,
    ) -> Option<(SurfaceGraphicsPlacement, Arc<RenderImage>)> {
        let decoding = |cache: &Self, serial: u64| {
            matches!(
                cache.entries.get(&serial),
                Some(Entry {
                    state: State::Decoding,
                    ..
                })
            )
        };
        if let Some(serial) = serial
            && decoding(self, serial)
            && slot.waiting.iter().all(|picture| picture.serial != serial)
        {
            slot.waiting.push(Picture {
                serial,
                placement: slot.placement.clone(),
            });
        }
        if let Some(landed) = slot
            .waiting
            .iter()
            .rposition(|picture| self.ready(picture.serial).is_some())
        {
            slot.shown = slot.waiting.drain(..=landed).next_back();
        }
        slot.waiting
            .retain(|picture| decoding(self, picture.serial));
        // Refused, broken or over budget: it will not come. What was there
        // stays only if this was to be a new version of it.
        let given_up = serial.is_none_or(|serial| {
            matches!(
                self.entries.get(&serial),
                Some(Entry {
                    state: State::Failed,
                    ..
                })
            )
        });
        let shown = slot.shown.as_ref()?;
        if given_up && !updates(&slot.placement, &shown.placement) {
            slot.shown = None;
            return None;
        }
        let texture = self.ready(shown.serial)?;
        let (tick, frame) = (self.tick, self.frame);
        if let Some(entry) = self.entries.get_mut(&shown.serial) {
            entry.used = now;
            entry.tick = tick;
            // A frame behind what the scene places: when both do not fit, the
            // old picture makes room for its replacement and for its neighbours.
            entry.frame = frame.saturating_sub(1);
        }
        let mut old = shown.placement.clone();
        (old.x, old.y) = (slot.placement.x, slot.placement.y);
        Some((old, texture))
    }

    fn ready(&self, serial: u64) -> Option<Arc<RenderImage>> {
        match &self.entries.get(&serial)?.state {
            State::Ready(texture) => Some(texture.clone()),
            State::Decoding | State::Failed => None,
        }
    }
}

impl super::super::TerminalPainter {
    /// The server run whose surface is painted next.
    pub(crate) fn set_boot(&mut self, boot: &str) {
        self.images.set_boot(boot);
    }
}

#[cfg(test)]
#[path = "image_slots_tests.rs"]
mod tests;
