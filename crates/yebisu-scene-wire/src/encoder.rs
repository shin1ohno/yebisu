//! The host's side: scenes in, bytes out.

use std::collections::{HashMap, HashSet, VecDeque};

use crate::{
    Error, Notes, Op, PathShape, Result, Scene, Tile, Viewport,
    diff::{Keyed, assign_masks, diff, key},
    envelope::{MessageType, Sealer},
    error::at_most,
    frame_body::{FrameHead, List, Segment, put_frame},
    limits::{
        MAX_BYTES_AHEAD, MAX_KEPT_OPERATIONS, MAX_LIVE_PATH_SEGMENTS, MAX_MASKS, MAX_OPERATIONS,
        MAX_PATHS, MAX_TILE_BYTES, MAX_TILES, MAX_UNACKNOWLEDGED, MAX_WINDOWS,
        UNACKNOWLEDGED_AT_ANY_WEIGHT,
    },
    message::Dropped,
    op::{Paint, Resources},
    path::{path_bytes, put_path},
    scene::Used,
    shelf::{Placed, Shelf},
    tidy::tidy,
    tile::{TILE_HEADER_BYTES, put_tile},
};

/// Small tiles and paths share a message up to about this size.
const BATCH_BYTES: usize = 256 << 10;

/// How much the client is asked to hold; never above the receiver's limits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget {
    pub tiles: usize,
    pub tile_bytes: usize,
    pub paths: usize,
    pub path_segments: usize,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            tiles: MAX_TILES,
            tile_bytes: MAX_TILE_BYTES,
            paths: MAX_PATHS,
            path_segments: MAX_LIVE_PATH_SEGMENTS,
        }
    }
}

/// What to send now, and what it was made of.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Encoded {
    /// One or more whole messages, in order.
    pub bytes: Vec<u8>,
    /// The frame in it, to be acknowledged; `None` when only notes changed.
    pub frame: Option<u32>,
    /// Whether the frame stands alone.
    pub keyframe: bool,
    /// Operations taken from the base frame.
    pub copied: usize,
    /// Operations sent.
    pub literal: usize,
    /// Operations left out because the client would refuse them.
    pub omitted: usize,
    /// Bytes of each message type, envelopes included.
    pub tile_bytes: usize,
    pub path_bytes: usize,
    pub frame_bytes: usize,
    pub notes_bytes: usize,
}

/// One window as the client last got it.
struct Sent {
    viewport: Viewport,
    /// The acknowledged list, if any, and the ones after it. Newest last.
    lists: VecDeque<(u32, Keyed)>,
    notes: Notes,
}

/// Turns whole scenes into `TILE`, `PATH`, `DROP`, `NOTES` and `FRAME`
/// messages of one epoch. Use it away from the main thread.
pub struct FrameEncoder {
    epoch: u32,
    viewport: Viewport,
    /// Windows that fill the client, covered ones included.
    mains: HashSet<u32>,
    budget: Budget,
    last_frame: u32,
    acknowledged: u32,
    /// Frames without an acknowledgement, and what each weighed.
    waiting: VecDeque<(u32, usize)>,
    windows: HashMap<u32, Sent>,
    client: Shelves,
    sealer: Sealer,
}

/// What the client holds; ids are wire ids.
struct Shelves {
    tiles: Shelf<Tile>,
    paths: Shelf<PathShape>,
}

impl Resources for Shelves {
    fn tile(&self, id: u32) -> Option<&Tile> {
        self.tiles.get(id)
    }

    fn path(&self, id: u32) -> Option<&PathShape> {
        self.paths.get(id)
    }
}

impl FrameEncoder {
    /// For the epoch and the size that `hello` or `resize` asked for.
    pub fn new(epoch: u32, viewport: Viewport) -> Result<Self> {
        Self::with_budget(epoch, viewport, Budget::default())
    }

    pub fn with_budget(epoch: u32, viewport: Viewport, budget: Budget) -> Result<Self> {
        viewport.check()?;
        let budget = Budget {
            tiles: budget.tiles.min(MAX_TILES),
            tile_bytes: budget.tile_bytes.min(MAX_TILE_BYTES),
            paths: budget.paths.min(MAX_PATHS),
            path_segments: budget.path_segments.min(MAX_LIVE_PATH_SEGMENTS),
        };
        Ok(Self {
            epoch,
            viewport,
            mains: HashSet::new(),
            budget,
            last_frame: 0,
            acknowledged: 0,
            waiting: VecDeque::new(),
            windows: HashMap::new(),
            client: Shelves {
                tiles: Shelf::new(budget.tiles, budget.tile_bytes),
                paths: Shelf::new(budget.paths, budget.path_segments),
            },
            sealer: Sealer::new(),
        })
    }

    /// Starts over for a new epoch: the client's shelf is empty again.
    pub fn restart(&mut self, epoch: u32, viewport: Viewport) -> Result<()> {
        let mut fresh = Self::with_budget(epoch, viewport, self.budget)?;
        fresh.mains = std::mem::take(&mut self.mains);
        *self = fresh;
        Ok(())
    }

    pub fn epoch(&self) -> u32 {
        self.epoch
    }

    pub fn viewport(&self) -> Viewport {
        self.viewport
    }

    /// Names a window that fills the client, as `window` with `main` does to the
    /// receiver: until it closes, its scenes must have the asked size. There can
    /// be several, one over the other.
    pub fn set_main(&mut self, window: u32) {
        self.mains.insert(window);
    }

    /// Forgets a window that closed.
    pub fn close(&mut self, window: u32) {
        self.windows.remove(&window);
        self.mains.remove(&window);
    }

    /// Whether a frame may be sent now. If not, keep only the newest scene.
    pub fn is_ready(&self) -> bool {
        let most = if self.is_light() {
            MAX_UNACKNOWLEDGED
        } else {
            UNACKNOWLEDGED_AT_ANY_WEIGHT
        };
        self.waiting.len() < most
    }

    /// Whether what is on its way fits a thin line, and the lists since the last
    /// acknowledged ones are all still kept by the client.
    fn is_light(&self) -> bool {
        let ahead: usize = self.waiting.iter().map(|(_, bytes)| bytes).sum();
        let lists = self.windows.values().flat_map(|sent| &sent.lists);
        let operations: usize = lists.map(|(_, keyed)| keyed.list.ops.len()).sum();
        ahead < MAX_BYTES_AHEAD && operations <= MAX_KEPT_OPERATIONS
    }

    /// Whether the client has taken every frame. Then only the lists it holds
    /// as a base still keep content alive.
    pub fn is_idle(&self) -> bool {
        self.waiting.is_empty()
    }

    /// The client has taken `frame` and every earlier one. An `ACK` of an
    /// older epoch is ignored.
    pub fn acknowledge(&mut self, epoch: u32, frame: u32) -> Result<()> {
        if epoch != self.epoch {
            return Ok(());
        }
        if frame > self.last_frame {
            return Err(Error::Missing {
                what: "frame",
                id: frame,
            });
        }
        self.acknowledged = self.acknowledged.max(frame);
        let acknowledged = self.acknowledged;
        while self
            .waiting
            .pop_front_if(|(id, _)| *id <= acknowledged)
            .is_some()
        {}
        for sent in self.windows.values_mut() {
            // The newest acknowledged list is the next base; older ones are done.
            while sent.lists.get(1).is_some_and(|(id, _)| *id <= acknowledged) {
                sent.lists.pop_front();
            }
        }
        Ok(())
    }

    /// The bytes that bring the client from what it has to this scene, or
    /// `None` when it shows exactly this already. Fails without sending or
    /// changing anything when the scene is above a limit, has another size
    /// than asked for, or [`is_ready`](Self::is_ready) is false.
    pub fn encode(&mut self, scene: &Scene, notes: &Notes) -> Result<Option<Encoded>> {
        if !self.is_ready() {
            return Err(Error::Busy);
        }
        let viewport = Viewport {
            width: scene.width,
            height: scene.height,
            scale: scene.scale,
        };
        viewport.check()?;
        let full_size = !self.mains.contains(&scene.window) || viewport == self.viewport;
        if viewport.scale != self.viewport.scale || !full_size {
            return Err(Error::Viewport);
        }
        if !self.windows.contains_key(&scene.window) {
            at_most("windows", self.windows.len() + 1, MAX_WINDOWS)?;
        }
        let notes = notes.fitted(scene.area());
        let tidy = tidy(scene);
        let mut ops = tidy.ops;
        at_most("operations", ops.len(), MAX_OPERATIONS)?;
        let frame = self
            .last_frame
            .checked_add(1)
            .ok_or_else(|| Error::limit("frames", usize::MAX, u32::MAX as usize))?;
        // Before anything changes: a table that cannot be built stops here.
        if ops.len() > MAX_MASKS {
            let whole = [Segment::Literal { count: ops.len() }];
            assign_masks(None, &whole, &ops)?;
        }
        let (tiles, paths) = self.place(scene, &mut ops, frame)?;
        let keys: Vec<u64> = ops.iter().map(key).collect();

        let mut encoded = Encoded {
            omitted: tidy.omitted,
            ..Encoded::default()
        };
        let sent = self.windows.get(&scene.window);
        let newest = sent
            .filter(|sent| sent.viewport == viewport)
            .and_then(|sent| sent.lists.back());
        let same_picture = newest.is_some_and(|(_, last)| last.list.ops == ops);
        let same_notes = sent.is_some_and(|sent| sent.notes == notes);
        if same_picture {
            let Some((id, _)) = newest.filter(|_| !same_notes) else {
                return Ok(None);
            };
            let id = *id;
            encoded.notes_bytes = self.put_notes(&mut encoded.bytes, scene.window, id, &notes)?;
            if let Some(sent) = self.windows.get_mut(&scene.window) {
                sent.notes = notes;
            }
            return Ok(Some(encoded));
        }

        self.put_content(&mut encoded, &tiles, &paths)?;
        if !same_notes {
            encoded.notes_bytes =
                self.put_notes(&mut encoded.bytes, scene.window, frame, &notes)?;
        }
        let list = self.put_list(&mut encoded, scene.window, viewport, frame, ops, &keys)?;
        encoded.frame = Some(frame);
        self.last_frame = frame;
        self.waiting.push_back((frame, encoded.bytes.len()));
        let sent = self.windows.entry(scene.window).or_insert_with(|| Sent {
            viewport,
            lists: VecDeque::new(),
            notes: Notes::default(),
        });
        if sent.viewport != viewport {
            sent.viewport = viewport;
            sent.lists.clear();
        }
        sent.lists.push_back((frame, Keyed { list, keys }));
        sent.notes = notes;
        Ok(Some(encoded))
    }

    /// Gives every operation wire ids in place of the host's.
    fn place(&mut self, scene: &Scene, ops: &mut [Op], frame: u32) -> Result<(Placed, Placed)> {
        let used: HashSet<Used> = ops.iter().filter_map(|op| op.paint.uses()).collect();
        let tiles = used.iter().filter_map(|used| match used {
            Used::Tile(id) => scene.tiles.get(id).map(|tile| (*id, tile)),
            Used::Path(_) => None,
        });
        let paths = used.iter().filter_map(|used| match used {
            Used::Path(id) => scene.paths.get(id).map(|path| (*id, path)),
            Used::Tile(_) => None,
        });
        let windows = &self.windows;
        let kept = |pick: fn(Used) -> Option<u32>| {
            let lists = windows.values().flat_map(|sent| &sent.lists);
            lists
                .flat_map(|(_, keyed)| &keyed.list.ops)
                .filter_map(|op| op.paint.uses().and_then(pick))
                .collect()
        };
        let tile_id = |used| match used {
            Used::Tile(id) => Some(id),
            Used::Path(_) => None,
        };
        let path_id = |used| match used {
            Used::Path(id) => Some(id),
            Used::Tile(_) => None,
        };
        // In the order of their ids, so equal input gives equal bytes.
        let client = &mut self.client;
        let tiles = client
            .tiles
            .plan(sorted(tiles).into_iter(), || kept(tile_id))?;
        let paths = client
            .paths
            .plan(sorted(paths).into_iter(), || kept(path_id))?;
        // Nothing below fails, so the shelves never hold what was not sent.
        let tiles = client.tiles.commit(tiles, frame);
        let paths = client.paths.commit(paths, frame);
        for op in ops {
            let (id, ids) = match &mut op.paint {
                Paint::Mask { tile, .. } | Paint::Image { tile, .. } => (tile, &tiles.ids),
                Paint::Path { path, .. } => (path, &paths.ids),
                _ => continue,
            };
            if let Some(wire) = ids.get(id) {
                *id = *wire;
            }
        }
        Ok((tiles, paths))
    }

    /// `DROP`, `TILE` and `PATH`, in this order.
    fn put_content(&mut self, encoded: &mut Encoded, tiles: &Placed, paths: &Placed) -> Result<()> {
        let dropped = Dropped::of(tiles, paths);
        let epoch = self.epoch;
        if !dropped.is_empty() {
            let mut body = Vec::new();
            dropped.put(&mut body);
            self.sealer
                .seal(MessageType::Drop, epoch, &body, &mut encoded.bytes)?;
        }
        let client = &self.client;
        let entries = tiles.fresh.iter().filter_map(|id| {
            let tile = client.tile(*id)?;
            Some((*id, tile, TILE_HEADER_BYTES + tile.bytes().len()))
        });
        let kind = MessageType::Tile;
        encoded.tile_bytes = put_batches(
            &mut self.sealer,
            kind,
            epoch,
            entries,
            put_tile,
            &mut encoded.bytes,
        )?;
        let entries = paths.fresh.iter().filter_map(|id| {
            let path = client.path(*id)?;
            Some((*id, path, path_bytes(path)))
        });
        let kind = MessageType::Path;
        encoded.path_bytes = put_batches(
            &mut self.sealer,
            kind,
            epoch,
            entries,
            put_path,
            &mut encoded.bytes,
        )?;
        Ok(())
    }

    fn put_notes(
        &mut self,
        bytes: &mut Vec<u8>,
        window: u32,
        frame: u32,
        notes: &Notes,
    ) -> Result<usize> {
        let before = self.windows.get(&window).map(|sent| &sent.notes);
        let body = notes.to_body(window, frame, before);
        let start = bytes.len();
        self.sealer
            .seal(MessageType::Notes, self.epoch, &body, bytes)?;
        Ok(bytes.len() - start)
    }

    /// The `FRAME`: against the last acknowledged list, or alone if that is
    /// missing or has little in common with the new one.
    fn put_list(
        &mut self,
        encoded: &mut Encoded,
        window: u32,
        viewport: Viewport,
        frame: u32,
        ops: Vec<Op>,
        keys: &[u64],
    ) -> Result<List> {
        let base = self
            .windows
            .get(&window)
            .filter(|sent| sent.viewport == viewport)
            .and_then(|sent| sent.lists.front())
            .filter(|(id, _)| *id <= self.acknowledged);
        let delta = base.and_then(|(id, base)| {
            let segments = diff(base, &ops, keys);
            let copied = copied(&segments);
            let (masks, index) = assign_masks(Some(&base.list), &segments, &ops).ok()?;
            (copied * 8 > ops.len()).then_some((*id, &base.list, segments, masks, index))
        });
        let (base, base_masks, segments, masks, index) = match delta {
            Some((id, base, segments, masks, index)) => {
                (id, base.masks.as_slice(), segments, masks, index)
            }
            None => {
                let segments = match ops.len() {
                    0 => Vec::new(),
                    count => vec![Segment::Literal { count }],
                };
                let (masks, index) = assign_masks(None, &segments, &ops)?;
                (0, [].as_slice(), segments, masks, index)
            }
        };
        let list = List { ops, masks, index };
        let head = FrameHead {
            window,
            frame,
            base,
            viewport,
        };
        let mut body = Vec::new();
        put_frame(&mut body, &head, base_masks, &list, &segments, &self.client);
        let start = encoded.bytes.len();
        self.sealer
            .seal(MessageType::Frame, self.epoch, &body, &mut encoded.bytes)?;
        encoded.frame_bytes = encoded.bytes.len() - start;
        encoded.keyframe = base == 0;
        encoded.copied = copied(&segments);
        encoded.literal = list.ops.len() - encoded.copied;
        Ok(list)
    }
}

fn copied(segments: &[Segment]) -> usize {
    segments
        .iter()
        .map(|segment| match segment {
            Segment::Copy { count, .. } => *count,
            Segment::Literal { .. } => 0,
        })
        .sum()
}

fn sorted<'a, T>(entries: impl Iterator<Item = (u32, &'a T)>) -> Vec<(u32, &'a T)> {
    let mut entries: Vec<_> = entries.collect();
    entries.sort_unstable_by_key(|(id, _)| *id);
    entries
}

/// Seals entries, several to a message. Returns the bytes added.
fn put_batches<'a, T: 'a>(
    sealer: &mut Sealer,
    kind: MessageType,
    epoch: u32,
    entries: impl Iterator<Item = (u32, &'a T, usize)>,
    put: fn(&mut Vec<u8>, u32, &T),
    out: &mut Vec<u8>,
) -> Result<usize> {
    let start = out.len();
    let mut body = Vec::new();
    for (id, value, bytes) in entries {
        if !body.is_empty() && body.len() + bytes > BATCH_BYTES {
            sealer.seal(kind, epoch, &body, out)?;
            body.clear();
        }
        put(&mut body, id, value);
    }
    if !body.is_empty() {
        sealer.seal(kind, epoch, &body, out)?;
    }
    Ok(out.len() - start)
}
