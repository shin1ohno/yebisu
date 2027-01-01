//! What the painter keeps between pictures: textures and built outlines.
//!
//! GPUI 0.3.12 has no public way to paint a tinted mask from pixels. So a mask
//! becomes one small picture per colour, with the colour in its RGB and the
//! coverage times the colour's alpha in its alpha. That is exact, needs no
//! filtering, and unlike an SVG sprite it can be let go of again
//! (`Window::drop_image`). A turned mask is sampled here as the sprite shader
//! would, into a picture of its own.
//!
//! Only what is small is made while painting. Outlines, large tiles and large
//! turned masks are ordered before a picture is shown ([`Store::order`]), made on
//! a worker and then [put](Store::put) here. Painting leaves out what is missing.
use super::{
    make::{build, crop, faded, pixels, pose_box, sample, texture, tinted},
    spend::Spend,
};
use gpui::{Path, PathVertex, Pixels, RenderImage, Window};
use std::{
    collections::HashSet,
    hash::{Hash, Hasher},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use yebisu_scene_client::Textures;
use yebisu_scene_wire::{
    Area, Matrix, Paint, PathShape, Rect, Rgba, Scene, Tile, TileFormat, limits::MAX_OPERATIONS,
};

/// Bytes of all textures, what is on the screen included.
const TEXTURE_BYTES: usize = 192 << 20;
/// A texture is in memory and in the atlas, four bytes for a pixel in each.
const PER_PIXEL: usize = 8;
/// What it takes beside its pixels. 322 bytes were measured without the atlas;
/// more is counted, so that there are never more than 49,152 of them.
const PER_TEXTURE: usize = 4096;
/// The part of the bytes for turned masks. A spinner needs a new one for every
/// picture and never an old one again.
const TURNED_PART: usize = 8;
/// Bytes of all built outlines.
const OUTLINE_BYTES: usize = 32 << 20;
/// What an outline takes beside its triangles.
const PER_OUTLINE: usize = 1024;

/// A tile with as many pixels is made on a worker.
const LARGE: usize = 256 * 256;
/// Pixels of turned masks that one picture samples while it is painted, about
/// two milliseconds. If it needs more, a worker makes them all.
const TURNED_HERE: usize = 64 * 1024;
/// Pixels that the worker samples for one picture.
const TURNED_MOST: usize = 2 << 20;
/// A turned mask this small is sampled whole, so scrolling does not change it.
const TURNED_WHOLE: usize = 256 * 256;
/// When this much time has gone by, outlines that are still to be built for a
/// picture are given up.
const PATIENCE: Duration = Duration::from_millis(500);

/// Ids start over with every epoch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TileKey {
    epoch: u32,
    tile: u32,
    look: Look,
}

/// In few pieces: a picture looks up one for each letter.
impl Hash for TileKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_u64(u64::from(self.epoch) << 32 | u64::from(self.tile));
        match self.look {
            Look::Tinted(Rgba { r, g, b, a }) => {
                state.write_u32(u32::from_le_bytes([r, g, b, a]));
            }
            look => look.hash(state),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Look {
    Tinted(Rgba),
    Turned {
        color: Rgba,
        size: [u32; 2],
        /// The bits of the matrix.
        matrix: [u32; 6],
        part: Rect,
    },
    Picture {
        opacity: u8,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct PathKey {
    epoch: u32,
    path: u32,
}

/// A built outline around its own origin, in points at the scale of its picture;
/// `None` when it could not be built.
type Outline = Option<Arc<Path<Pixels>>>;

/// A turned mask: the picture, and where it goes relative to the operation's
/// own corner.
pub(super) struct Turned {
    pub(super) image: Arc<RenderImage>,
    pub(super) part: Rect,
}

/// What an operation wants to be turned, and how far it can be seen.
#[derive(Clone, Copy, Debug)]
pub(super) struct Turn {
    pub(super) rect: Rect,
    pub(super) matrix: Matrix,
    pub(super) clip: Area,
    pub(super) color: Rgba,
}

impl Turn {
    /// The pixels to sample, relative to the operation's own corner, or nothing.
    fn part(&self) -> Option<Rect> {
        let own = pose_box(self.rect, &self.matrix);
        let clip = self.clip.rect();
        let seen = Rect {
            x: clip.x.saturating_sub(self.rect.x),
            y: clip.y.saturating_sub(self.rect.y),
            ..clip
        };
        let part = if pixels(own) <= TURNED_WHOLE {
            own
        } else {
            crop(own, seen)
        };
        (pixels(part) > 0).then_some(part)
    }

    fn look(&self, part: Rect) -> Look {
        let ([xx, xy, yx, yy], [x, y]) = (self.matrix.linear, self.matrix.translation);
        Look::Turned {
            color: self.color,
            size: [self.rect.w, self.rect.h],
            matrix: [xx, xy, yx, yy, x, y].map(f32::to_bits),
            part,
        }
    }
}

/// What has to be made before a picture is shown.
#[derive(Default)]
pub(super) struct Order {
    flat: Vec<(TileKey, Arc<Tile>)>,
    turned: Vec<(TileKey, Arc<Tile>, Turn)>,
    /// The last is the points for a pixel.
    outlines: Vec<(PathKey, Arc<PathShape>, f32)>,
    /// What is in it already, and what it comes to.
    tiles: HashSet<TileKey>,
    paths: HashSet<PathKey>,
    flat_bytes: usize,
    turned_pixels: usize,
}

/// What came of an order.
#[derive(Default)]
pub(super) struct Made {
    images: Vec<(TileKey, Arc<RenderImage>)>,
    outlines: Vec<(PathKey, Outline)>,
}

impl Order {
    pub(super) fn is_empty(&self) -> bool {
        self.flat.is_empty() && self.turned.is_empty() && self.outlines.is_empty()
    }

    /// Makes everything, for as long as `stop` does not say that nobody wants it
    /// any more. Runs on a worker.
    pub(super) fn make(self, stop: &AtomicBool) -> Made {
        let mut made = Made::default();
        let start = Instant::now();
        for (key, tile) in self.flat {
            if stop.load(Ordering::Relaxed) {
                return made;
            }
            let bytes = match key.look {
                Look::Tinted(color) => tinted(tile.bytes(), color),
                Look::Picture { opacity } => faded(tile.bytes(), opacity),
                Look::Turned { .. } => continue,
            };
            let size = [tile.width(), tile.height()].map(u32::from);
            made.images.push((key, texture(size, bytes)));
        }
        for (key, tile, turn) in self.turned {
            if stop.load(Ordering::Relaxed) {
                return made;
            }
            if let Look::Turned { part, .. } = key.look {
                let bytes = sample(&tile, turn.color, turn.rect, &turn.matrix, part);
                made.images.push((key, texture([part.w, part.h], bytes)));
            }
        }
        for (key, shape, unit) in self.outlines {
            if stop.load(Ordering::Relaxed) {
                return made;
            }
            let late = start.elapsed() > PATIENCE;
            let outline = if late { None } else { build(&shape, unit) };
            made.outlines.push((key, outline.map(Arc::new)));
        }
        made
    }
}

pub(crate) struct Store {
    images: Textures<TileKey, Arc<RenderImage>>,
    turned: Textures<TileKey, Arc<RenderImage>>,
    outlines: Textures<PathKey, Outline>,
    /// What this picture has left to spend.
    pub(super) spend: Spend,
    /// Pixels of turned masks that it may still sample.
    turned_here: usize,
    /// Epochs of the last picture.
    epochs: Vec<u32>,
    /// Some textures were put off to the next picture.
    unfinished: bool,
}

impl Default for Store {
    fn default() -> Self {
        Self::with_budget(TEXTURE_BYTES)
    }
}

/// What a texture is counted as.
pub(super) const fn cost(pixels: usize) -> usize {
    pixels.saturating_mul(PER_PIXEL).saturating_add(PER_TEXTURE)
}

fn is_mask(tile: &Tile) -> bool {
    tile.format() == TileFormat::Coverage
}

fn size_of_tile(tile: &Tile) -> usize {
    usize::from(tile.width()) * usize::from(tile.height())
}

impl Store {
    pub(super) fn with_budget(bytes: usize) -> Self {
        Self {
            images: Textures::new(bytes - bytes / TURNED_PART),
            turned: Textures::new(bytes / TURNED_PART),
            outlines: Textures::new(OUTLINE_BYTES.min(bytes)),
            spend: Spend::default(),
            turned_here: TURNED_HERE,
            epochs: Vec::new(),
            unfinished: false,
        }
    }

    /// Call before the windows of one picture are painted. What belongs to
    /// other epochs can never be asked for again.
    pub(super) fn next_picture(&mut self, epochs: Vec<u32>, area: u64) {
        self.images.next_picture();
        self.turned.next_picture();
        self.outlines.next_picture();
        self.spend = Spend::on(area);
        self.turned_here = TURNED_HERE;
        self.unfinished = false;
        if self.epochs != epochs {
            self.images.retain(|key| epochs.contains(&key.epoch));
            self.turned.retain(|key| epochs.contains(&key.epoch));
            self.outlines.retain(|key| epochs.contains(&key.epoch));
            self.epochs = epochs;
        }
    }

    /// Releases what is no longer held. Returns whether another picture is
    /// needed to finish this one. Each one makes more textures or finds the store
    /// full, so this ends.
    pub(super) fn end_picture(&mut self, window: &mut Window) -> bool {
        self.release(window);
        std::mem::take(&mut self.unfinished)
    }

    /// Lets go of everything; the surface closes.
    pub(super) fn clear(&mut self, window: &mut Window) {
        self.images.retain(|_| false);
        self.turned.retain(|_| false);
        self.outlines.retain(|_| false);
        self.epochs.clear();
        self.release(window);
    }

    fn release(&mut self, window: &mut Window) {
        let turned = self.turned.take_evicted();
        for image in self.images.take_evicted().into_iter().chain(turned) {
            // The atlas has nothing to report for a removal.
            let _removed = window.drop_image(image);
        }
        drop(self.outlines.take_evicted());
    }

    pub(crate) fn len(&self) -> usize {
        self.images.len() + self.turned.len()
    }

    /// As they are counted, which is more than their pixels.
    pub(crate) fn bytes(&self) -> usize {
        self.images.bytes() + self.turned.bytes()
    }

    /// What painting these pictures needs, is not here, and can take long.
    pub(super) fn order<'a>(&self, pictures: impl IntoIterator<Item = (&'a Scene, u32)>) -> Order {
        let mut order = Order::default();
        // Those of the new pictures and of the ones on the screen; no more are
        // painted (`spend.rs`).
        let mut left = 2 * MAX_OPERATIONS;
        for (scene, epoch) in pictures {
            // Most pictures have no large tile, and then no flat mask is looked up.
            let has_large = scene.tiles.values().any(|tile| size_of_tile(tile) >= LARGE);
            let looked_at = scene.ops.len().min(left);
            left -= looked_at;
            for op in scene.ops.iter().take(looked_at) {
                match op.paint {
                    Paint::Path { path, .. } => self.order_outline(&mut order, scene, epoch, path),
                    Paint::Mask {
                        tile,
                        rect,
                        color,
                        matrix: Some(matrix),
                    } => {
                        let turn = Turn {
                            rect,
                            matrix,
                            clip: op.clip,
                            color,
                        };
                        self.order_turned(&mut order, scene, epoch, tile, turn);
                    }
                    Paint::Mask { tile, color, .. } if has_large => {
                        self.order_flat(&mut order, scene, epoch, tile, Look::Tinted(color));
                    }
                    Paint::Image { tile, opacity, .. } if has_large => {
                        self.order_flat(&mut order, scene, epoch, tile, Look::Picture { opacity });
                    }
                    _ => {}
                }
            }
        }
        if order.turned_pixels <= TURNED_HERE {
            order.turned.clear();
        }
        order
    }

    fn order_outline(&self, order: &mut Order, scene: &Scene, epoch: u32, path: u32) {
        let key = PathKey { epoch, path };
        if let Some(shape) = scene.paths.get(&path)
            && !self.outlines.contains(&key)
            && order.paths.insert(key)
        {
            let unit = 1.0 / scene.scale;
            order.outlines.push((key, shape.clone(), unit));
        }
    }

    fn order_turned(&self, order: &mut Order, scene: &Scene, epoch: u32, id: u32, turn: Turn) {
        let (Some(tile), Some(part)) = (scene.tiles.get(&id), turn.part()) else {
            return;
        };
        let key = TileKey {
            epoch,
            tile: id,
            look: turn.look(part),
        };
        let sum = order.turned_pixels.saturating_add(pixels(part));
        if is_mask(tile)
            && sum <= TURNED_MOST
            && !self.turned.contains(&key)
            && order.tiles.insert(key)
        {
            order.turned_pixels = sum;
            order.turned.push((key, tile.clone(), turn));
        }
    }

    fn order_flat(&self, order: &mut Order, scene: &Scene, epoch: u32, id: u32, look: Look) {
        let Some(tile) = scene.tiles.get(&id) else {
            return;
        };
        let size = size_of_tile(tile);
        if size < LARGE {
            return;
        }
        let key = TileKey {
            epoch,
            tile: id,
            look,
        };
        let sum = order.flat_bytes.saturating_add(cost(size));
        if sum <= TEXTURE_BYTES && !self.images.contains(&key) && order.tiles.insert(key) {
            order.flat_bytes = sum;
            order.flat.push((key, tile.clone()));
        }
    }

    /// Takes what a worker has made, before its picture is painted.
    pub(super) fn put(&mut self, made: Made) {
        for (key, image) in made.images {
            let size = image.size(0);
            let bytes =
                cost(size.width.0.unsigned_abs() as usize * size.height.0.unsigned_abs() as usize);
            let store = match key.look {
                Look::Turned { .. } => &mut self.turned,
                _ => &mut self.images,
            };
            // Without room it is left out of the picture.
            let _fits = store.insert(key, bytes, image);
        }
        for (key, outline) in made.outlines {
            let corners = outline.as_ref().map_or(0, |path| path.vertices.len());
            let bytes = PER_OUTLINE + corners * size_of::<PathVertex<Pixels>>();
            let _fits = self.outlines.insert(key, bytes, outline);
        }
    }

    /// The mask in one colour.
    pub(super) fn mask(
        &mut self,
        epoch: u32,
        id: u32,
        tile: &Tile,
        color: Rgba,
    ) -> Option<Arc<RenderImage>> {
        self.flat(epoch, id, Look::Tinted(color), tile, || {
            tinted(tile.bytes(), color)
        })
    }

    /// A picture with an opacity of its own.
    pub(super) fn picture(
        &mut self,
        epoch: u32,
        id: u32,
        tile: &Tile,
        opacity: u8,
    ) -> Option<Arc<RenderImage>> {
        self.flat(epoch, id, Look::Picture { opacity }, tile, || {
            faded(tile.bytes(), opacity)
        })
    }

    fn flat(
        &mut self,
        epoch: u32,
        tile_id: u32,
        look: Look,
        tile: &Tile,
        bytes: impl FnOnce() -> Vec<u8>,
    ) -> Option<Arc<RenderImage>> {
        let key = TileKey {
            epoch,
            tile: tile_id,
            look,
        };
        if let Some(image) = self.images.get(&key) {
            return Some(image.clone());
        }
        let pixels = size_of_tile(tile);
        if pixels >= LARGE {
            return None;
        }
        if !self.spend.has_room_for_texture(pixels) {
            self.unfinished = true;
            return None;
        }
        let size = [tile.width(), tile.height()].map(u32::from);
        let make = || texture(size, bytes());
        let image = self.images.get_or_make(key, cost(pixels), make)?.clone();
        self.spend.texture(pixels);
        Some(image)
    }

    /// The mask of an operation after its matrix, as far as it can be seen.
    pub(super) fn turned(
        &mut self,
        epoch: u32,
        id: u32,
        tile: &Tile,
        turn: Turn,
    ) -> Option<Turned> {
        let part = turn.part().filter(|_| is_mask(tile))?;
        let key = TileKey {
            epoch,
            tile: id,
            look: turn.look(part),
        };
        let size = pixels(part);
        if !self.turned.contains(&key) {
            self.turned_here = self.turned_here.checked_sub(size)?;
        }
        let image = self.turned.get_or_make(key, cost(size), || {
            let bytes = sample(tile, turn.color, turn.rect, &turn.matrix, part);
            texture([part.w, part.h], bytes)
        })?;
        Some(Turned {
            image: image.clone(),
            part,
        })
    }

    /// The outline around its own origin, in points at the scale of its picture.
    pub(super) fn outline(&mut self, epoch: u32, path: u32) -> Option<Arc<Path<Pixels>>> {
        self.outlines.get(&PathKey { epoch, path })?.clone()
    }
}

#[cfg(test)]
#[path = "textures_tests.rs"]
mod tests;
