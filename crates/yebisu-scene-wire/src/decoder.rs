//! The client's side: messages in, frames out.

use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
};

use crate::{
    ClientMessage, Error, Frame, HostControl, Notes, Op, PathShape, RawMessage, Result,
    ResyncReason, Scene, Tile, Viewport,
    bytes::Reader,
    envelope::MessageType,
    error::at_most,
    frame_body::{Base, FrameHead, List, read_head, read_list},
    geometry::Area,
    limits::{
        KEPT_LISTS, MAX_KEPT_OPERATIONS, MAX_LIVE_PATH_SEGMENTS, MAX_PATHS, MAX_TILE_BYTES,
        MAX_TILES, MAX_WINDOWS, UNACKNOWLEDGED_AT_ANY_WEIGHT,
    },
    message::Dropped,
    notes::{NotesMessage, read_notes, window_of},
    op::Resources,
    path::read_paths,
    scene::Used,
    tile::read_tiles,
};

/// What one message changed.
#[derive(Clone, Debug, PartialEq)]
pub enum Update {
    /// Nothing to do: the message belongs to an older epoch, or waits for
    /// its frame.
    None,
    /// New tiles, so textures can be made before the frame that uses them.
    Tiles(Vec<(u32, Arc<Tile>)>),
    Paths(Vec<(u32, Arc<PathShape>)>),
    /// No later frame uses these; their textures can go once the frame of
    /// each window that is on screen is the newest one.
    Dropped {
        tiles: Vec<u32>,
        paths: Vec<u32>,
    },
    /// The newest state of a window. The same id again means new notes only.
    Frame(Frame),
    Control(HostControl),
}

/// Holds what the host has sent, within the limits, and turns every message
/// into a validated [`Update`]. A refused message changes nothing.
///
/// The client numbers the epochs: [`begin`](Self::begin) before `hello` and
/// `resize`, [`resync`](Self::resync) after a refused message. What still
/// arrives from an older epoch is ignored.
#[derive(Clone)]
pub struct FrameDecoder {
    epoch: u32,
    viewport: Viewport,
    /// Open windows, and which of them is the main one. They outlive epochs.
    windows: HashMap<u32, bool>,
    shown: HashMap<u32, Shown>,
    last_frame: u32,
    held: Held,
}

/// The living tiles and paths of the epoch.
#[derive(Clone, Default)]
struct Held {
    tiles: HashMap<u32, Arc<Tile>>,
    tile_bytes: usize,
    last_tile: u32,
    paths: HashMap<u32, Arc<PathShape>>,
    path_segments: usize,
    last_path: u32,
}

/// One window.
#[derive(Clone, Default)]
struct Shown {
    /// Newest last; an older one may still be the next base.
    recent: VecDeque<Recent>,
    notes: Arc<Notes>,
    /// Notes that came ahead of their frame.
    ahead: Option<(u32, Arc<Notes>)>,
}

impl Shown {
    /// Whether the oldest list has to go before one more of so many operations.
    fn is_full(&self, more: usize) -> bool {
        let kept = self.recent.iter().map(|recent| recent.scene.ops.len());
        let operations = kept.sum::<usize>() + more;
        self.recent.len() >= KEPT_LISTS
            || (self.recent.len() >= UNACKNOWLEDGED_AT_ANY_WEIGHT
                && operations > MAX_KEPT_OPERATIONS)
    }
}

#[derive(Clone)]
struct Recent {
    frame: u32,
    scene: Arc<Scene>,
    /// The mask table of its message, and the mask of each operation.
    masks: Vec<Area>,
    index: Vec<u16>,
}

impl Recent {
    fn as_base(&self) -> Base<'_> {
        Base {
            ops: &self.scene.ops,
            masks: &self.masks,
            index: &self.index,
        }
    }
}

impl Resources for Held {
    fn tile(&self, id: u32) -> Option<&Tile> {
        self.tiles.get(&id).map(Arc::as_ref)
    }

    fn path(&self, id: u32) -> Option<&PathShape> {
        self.paths.get(&id).map(Arc::as_ref)
    }
}

impl FrameDecoder {
    /// Starts at epoch 1; send `hello` with it.
    pub fn new(viewport: Viewport) -> Result<Self> {
        Self::starting_at(1, viewport)
    }

    /// For a link that is dialled again: a later epoch than any before, so an
    /// epoch and a tile id name the same pixels for as long as the app runs.
    pub fn starting_at(epoch: u32, viewport: Viewport) -> Result<Self> {
        viewport.check()?;
        if epoch == 0 {
            return Err(Error::Range("first epoch"));
        }
        Ok(Self {
            epoch,
            viewport,
            windows: HashMap::new(),
            shown: HashMap::new(),
            last_frame: 0,
            held: Held::default(),
        })
    }

    /// The epoch for the envelopes of messages to the host.
    pub fn epoch(&self) -> u32 {
        self.epoch
    }

    pub fn viewport(&self) -> Viewport {
        self.viewport
    }

    /// Forgets everything for another size or scale and returns the new
    /// epoch, for the envelope of `resize`.
    pub fn begin(&mut self, viewport: Viewport) -> Result<u32> {
        viewport.check()?;
        let epoch = self
            .epoch
            .checked_add(1)
            .ok_or(Error::Range("next epoch"))?;
        self.epoch = epoch;
        self.viewport = viewport;
        self.shown.clear();
        self.last_frame = 0;
        self.held = Held::default();
        Ok(epoch)
    }

    /// Forgets everything and returns the `RESYNC` to send: the host starts
    /// over in the new epoch.
    pub fn resync(&mut self, reason: ResyncReason) -> Result<Vec<u8>> {
        let epoch = self.begin(self.viewport)?;
        ClientMessage::Resync(reason).to_bytes(epoch)
    }

    /// The `ACK` to send once a frame is painted or a newer one replaced it.
    pub fn acknowledgement(&self, frame: &Frame) -> Result<Vec<u8>> {
        ClientMessage::Ack(frame.id).to_bytes(self.epoch)
    }

    /// Validates a whole message, then applies it.
    pub fn apply(&mut self, message: &RawMessage) -> Result<Update> {
        // Windows, links and the clipboard do not depend on the picture.
        if message.kind == MessageType::Control {
            return self.control(&message.body);
        }
        if message.epoch < self.epoch {
            return Ok(Update::None);
        }
        if message.epoch > self.epoch {
            return Err(Error::Epoch {
                got: message.epoch,
                current: self.epoch,
            });
        }
        match message.kind {
            MessageType::Tile => self.held.add_tiles(&message.body).map(Update::Tiles),
            MessageType::Path => self.held.add_paths(&message.body).map(Update::Paths),
            MessageType::Drop => self.drop_content(&message.body),
            MessageType::Frame => self.frame(&message.body).map(Update::Frame),
            MessageType::Notes => self.notes(&message.body),
            kind @ (MessageType::Control | MessageType::Ack | MessageType::Resync) => {
                Err(Error::Direction(kind as u8))
            }
        }
    }

    fn control(&mut self, body: &[u8]) -> Result<Update> {
        let control = HostControl::read(body)?;
        match control {
            HostControl::Window { win, main, .. } => {
                if !self.windows.contains_key(&win) {
                    at_most("windows", self.windows.len() + 1, MAX_WINDOWS)?;
                }
                self.windows.insert(win, main);
            }
            HostControl::Closed { win } => {
                self.windows.remove(&win);
                self.shown.remove(&win);
            }
            _ => {}
        }
        Ok(Update::Control(control))
    }

    fn drop_content(&mut self, body: &[u8]) -> Result<Update> {
        let Dropped { tiles, paths } = Dropped::read(body)?;
        let used = |scene: &Scene| {
            let tile = tiles.iter().find(|id| scene.tiles.contains_key(id));
            tile.or_else(|| paths.iter().find(|id| scene.paths.contains_key(id)))
                .copied()
        };
        let newest = self.shown.values().filter_map(|shown| shown.recent.back());
        if let Some(id) = newest.filter_map(|recent| used(&recent.scene)).next() {
            return Err(Error::InUse(id));
        }
        self.held.remove(&tiles, &paths)?;
        // An older list with a dropped id can be no base any more, and must
        // not keep its pixels alive.
        for shown in self.shown.values_mut() {
            shown.recent.retain(|recent| used(&recent.scene).is_none());
        }
        Ok(Update::Dropped { tiles, paths })
    }

    fn frame(&mut self, body: &[u8]) -> Result<Frame> {
        let mut reader = Reader::new(body);
        let head = read_head(&mut reader)?;
        self.check_head(&head)?;
        let shown = self.shown.get(&head.window);
        let base = match head.base {
            0 => None,
            id => Some(
                shown
                    .and_then(|shown| shown.recent.iter().find(|recent| recent.frame == id))
                    .filter(|recent| {
                        let size = (recent.scene.width, recent.scene.height);
                        size == (head.viewport.width, head.viewport.height)
                    })
                    .ok_or(Error::Missing {
                        what: "base frame",
                        id,
                    })?,
            ),
        };
        let list = read_list(reader, &head, base.map(Recent::as_base), &self.held)?;
        let notes = match shown {
            Some(Shown {
                ahead: Some((frame, notes)),
                ..
            }) => {
                if *frame != head.frame {
                    return Err(Error::Order {
                        what: "frame after its notes",
                        id: head.frame,
                        last: *frame,
                    });
                }
                notes.clone()
            }
            Some(shown) => shown.notes.clone(),
            None => Arc::default(),
        };
        notes.check(Area::window(head.viewport.width, head.viewport.height))?;
        let List { ops, masks, index } = list;
        let scene = Arc::new(self.held.scene(&head, ops)?);

        self.last_frame = head.frame;
        let shown = self.shown.entry(head.window).or_default();
        shown.ahead = None;
        shown.notes = notes.clone();
        while shown.is_full(scene.ops.len()) {
            shown.recent.pop_front();
        }
        shown.recent.push_back(Recent {
            frame: head.frame,
            scene: scene.clone(),
            masks,
            index,
        });
        Ok(Frame {
            id: head.frame,
            scene,
            notes,
        })
    }

    fn check_head(&self, head: &FrameHead) -> Result<()> {
        let main = self.windows.get(&head.window).ok_or(Error::Missing {
            what: "window",
            id: head.window,
        })?;
        if head.frame <= self.last_frame {
            return Err(Error::Order {
                what: "frame",
                id: head.frame,
                last: self.last_frame,
            });
        }
        if head.viewport.scale != self.viewport.scale || (*main && head.viewport != self.viewport) {
            return Err(Error::Viewport);
        }
        Ok(())
    }

    fn notes(&mut self, body: &[u8]) -> Result<Update> {
        // The last ones that came, also when their frame is still to come.
        let before = self.shown.get(&window_of(body)?);
        let before = before.map(|shown| match &shown.ahead {
            Some((_, notes)) => notes.as_ref(),
            None => shown.notes.as_ref(),
        });
        let NotesMessage {
            window,
            frame,
            notes,
        } = read_notes(body, before)?;
        if !self.windows.contains_key(&window) {
            return Err(Error::Missing {
                what: "window",
                id: window,
            });
        }
        let notes = Arc::new(notes);
        if frame > self.last_frame {
            self.shown.entry(window).or_default().ahead = Some((frame, notes));
            return Ok(Update::None);
        }
        let shown = self.shown.get_mut(&window);
        let (shown, scene) = shown
            .and_then(|shown| {
                let newest = shown.recent.back().filter(|recent| recent.frame == frame)?;
                let scene = newest.scene.clone();
                Some((shown, scene))
            })
            .ok_or(Error::Order {
                what: "notes for frame",
                id: frame,
                last: self.last_frame,
            })?;
        notes.check(scene.area())?;
        shown.notes = notes.clone();
        Ok(Update::Frame(Frame {
            id: frame,
            scene,
            notes,
        }))
    }
}

impl Held {
    fn add_tiles(&mut self, body: &[u8]) -> Result<Vec<(u32, Arc<Tile>)>> {
        let tiles = read_tiles(body)?;
        let last = ascending("tile", self.last_tile, tiles.iter().map(|(id, _)| *id))?;
        at_most("tiles", self.tiles.len() + tiles.len(), MAX_TILES)?;
        let bytes: usize = tiles.iter().map(|(_, tile)| tile.bytes().len()).sum();
        at_most("tile bytes", self.tile_bytes + bytes, MAX_TILE_BYTES)?;
        self.last_tile = last;
        self.tile_bytes += bytes;
        Ok(keep(&mut self.tiles, tiles))
    }

    fn add_paths(&mut self, body: &[u8]) -> Result<Vec<(u32, Arc<PathShape>)>> {
        let paths = read_paths(body)?;
        let last = ascending("path", self.last_path, paths.iter().map(|(id, _)| *id))?;
        at_most("paths", self.paths.len() + paths.len(), MAX_PATHS)?;
        let segments: usize = paths.iter().map(|(_, path)| path.segment_count()).sum();
        at_most(
            "living path segments",
            self.path_segments + segments,
            MAX_LIVE_PATH_SEGMENTS,
        )?;
        self.last_path = last;
        self.path_segments += segments;
        Ok(keep(&mut self.paths, paths))
    }

    fn remove(&mut self, tiles: &[u32], paths: &[u32]) -> Result<()> {
        // Ascending ids also cannot repeat.
        ascending("dropped tile", 0, tiles.iter().copied())?;
        ascending("dropped path", 0, paths.iter().copied())?;
        let gone = |what, id: Option<&u32>| match id {
            Some(id) => Err(Error::Missing { what, id: *id }),
            None => Ok(()),
        };
        gone("tile", tiles.iter().find(|id| !self.tiles.contains_key(id)))?;
        gone("path", paths.iter().find(|id| !self.paths.contains_key(id)))?;
        for tile in tiles.iter().filter_map(|id| self.tiles.remove(id)) {
            self.tile_bytes -= tile.bytes().len();
        }
        for path in paths.iter().filter_map(|id| self.paths.remove(id)) {
            self.path_segments -= path.segment_count();
        }
        Ok(())
    }

    /// The scene with exactly the tiles and paths it uses.
    fn scene(&self, head: &FrameHead, ops: Vec<Op>) -> Result<Scene> {
        let mut scene = Scene {
            window: head.window,
            width: head.viewport.width,
            height: head.viewport.height,
            scale: head.viewport.scale,
            ..Scene::default()
        };
        for used in ops.iter().filter_map(|op| op.paint.uses()) {
            match used {
                Used::Tile(id) if !scene.tiles.contains_key(&id) => {
                    let missing = Error::Missing { what: "tile", id };
                    let tile = self.tiles.get(&id).ok_or(missing)?;
                    scene.tiles.insert(id, tile.clone());
                }
                Used::Path(id) if !scene.paths.contains_key(&id) => {
                    let missing = Error::Missing { what: "path", id };
                    let path = self.paths.get(&id).ok_or(missing)?;
                    scene.paths.insert(id, path.clone());
                }
                _ => {}
            }
        }
        scene.ops = ops;
        Ok(scene)
    }
}

/// Checks that ids are new and in order; returns the last.
fn ascending(what: &'static str, last: u32, ids: impl Iterator<Item = u32>) -> Result<u32> {
    ids.into_iter().try_fold(last, |last, id| {
        if id > last {
            return Ok(id);
        }
        Err(Error::Order { what, id, last })
    })
}

fn keep<T>(living: &mut HashMap<u32, Arc<T>>, new: Vec<(u32, T)>) -> Vec<(u32, Arc<T>)> {
    let new: Vec<_> = new
        .into_iter()
        .map(|(id, value)| (id, Arc::new(value)))
        .collect();
    living.extend(new.iter().cloned());
    new
}
