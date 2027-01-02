//! Which pictures are on the screen: the newest ones of the windows that the
//! host shows, or the last ones there were while nothing newer has come.

use std::{
    collections::{BTreeMap, HashSet},
    sync::Arc,
};

use yebisu_scene_wire::{Op, Scene, Segment, limits::MAX_TILE_BYTES};

use crate::{Event, Fit, News, OpenWindow, Placement, Point, Shown};

/// The pictures the app holds. The newest `main` window covers all windows
/// opened before it; smaller ones opened after it lie on top. That is what the
/// host does too: it paints no covered window. The last picture of one is
/// kept, because the host sends none if it looks the same when it is seen
/// again.
#[derive(Debug, Default)]
pub struct Screen {
    connection: u64,
    windows: Arc<Vec<OpenWindow>>,
    frames: BTreeMap<u32, Arc<Shown>>,
    layers: Vec<Arc<Shown>>,
    connected: bool,
    live: bool,
}

/// What the pictures of a screen hold, each tile and outline once.
#[derive(Default)]
struct Weight {
    bytes: usize,
    counted: HashSet<*const u8>,
}

impl Weight {
    /// Adds `scene` if it has to be there, or if all of them together stay within
    /// what the wire allows one epoch to hold.
    fn carries(&mut self, scene: &Scene, has_to: bool) -> bool {
        let tiles = scene.tiles.values().map(|tile| {
            let bytes = tile.bytes();
            (bytes.as_ptr(), bytes.len())
        });
        let paths = scene.paths.values().map(|path| {
            let bytes = path.segment_count() * size_of::<Segment>();
            (Arc::as_ptr(path).cast(), bytes)
        });
        let mut new: Vec<_> = tiles.chain(paths).collect();
        new.retain(|(at, _)| !self.counted.contains(at));
        let bytes: usize = new.iter().map(|(_, bytes)| bytes).sum();
        let bytes = self.bytes + bytes + scene.ops.len() * size_of::<Op>();
        let stays = has_to || bytes <= MAX_TILE_BYTES;
        if stays {
            self.bytes = bytes;
            self.counted.extend(new.into_iter().map(|(at, _)| at));
        }
        stays
    }
}

impl Screen {
    /// Takes the windows and frames of `news` and returns its events, which
    /// come first in time: handle them before painting.
    pub fn update(&mut self, news: News) -> Vec<Event> {
        let News {
            status,
            connection,
            windows,
            frames,
            events,
            ..
        } = news;
        if self.connection != connection {
            self.connection = connection;
            self.frames.clear();
        }
        self.windows = windows;
        self.connected = status.is_connected();
        self.frames.retain(|win, shown| {
            let open = is_open(&self.windows, *win);
            if !open {
                // It may stay on the screen as a memory, and no newer frame
                // of its window will speak for it.
                shown.painted();
            }
            open
        });
        self.add(frames);
        events
    }

    /// Takes frames that were not in the last `news`, because something had to be
    /// made for them first. Those of a window or a connection that has ended
    /// meanwhile are dropped.
    pub fn add(&mut self, frames: Vec<Shown>) {
        for shown in frames {
            let of_now = shown.uplink().connection() == self.connection;
            if !of_now || !is_open(&self.windows, shown.window()) {
                continue;
            }
            if let Some(old) = self.frames.get(&shown.window()) {
                shown.replaces(old);
            }
            self.frames.insert(shown.window(), Arc::new(shown));
        }
        self.let_go_of_old_epochs();

        // A window without a picture does not count yet: what it will cover
        // stays until it comes.
        let drawn: Vec<_> = self
            .windows
            .iter()
            .filter_map(|window| Some((window.main, self.frames.get(&window.win)?)))
            .collect();
        let first = drawn.iter().rposition(|(main, _)| *main).unwrap_or(0);
        let (covered, layers) = drawn.split_at_checked(first).unwrap_or_default();
        for (_, shown) in covered {
            // Nobody will paint it, and it must not hold up the ones on top.
            shown.painted();
        }
        self.live = !layers.is_empty() && self.connected;
        if !layers.is_empty() {
            self.layers = layers.iter().map(|(_, shown)| Arc::clone(shown)).collect();
        }
    }

    /// The limits of the wire hold for one epoch, and every window keeps its
    /// picture until it is painted again. So pictures of epochs that are over stay
    /// only as far as all of them together keep to the limit of one, the newest
    /// first. In a new epoch the host paints every window anew that is seen.
    fn let_go_of_old_epochs(&mut self) {
        let newest = self.frames.values().map(|shown| shown.epoch()).max();
        let is_old = |shown: &Shown| Some(shown.epoch()) != newest;
        if !self.frames.values().any(|shown| is_old(shown)) {
            return;
        }
        let mut order: Vec<_> = self.frames.values().cloned().collect();
        order.sort_by_key(|shown| std::cmp::Reverse((shown.epoch(), shown.frame().id)));
        let mut weight = Weight::default();
        for shown in order {
            if !weight.carries(shown.scene(), !is_old(&shown)) {
                self.frames.remove(&shown.window());
            }
        }
    }

    /// The connection that the windows belong to.
    pub fn connection(&self) -> u64 {
        self.connection
    }

    /// All windows of the connection, covered ones included, the one at the back
    /// first.
    pub fn windows(&self) -> &[OpenWindow] {
        &self.windows
    }

    /// The pictures to paint, the one at the back first.
    pub fn layers(&self) -> &[Arc<Shown>] {
        &self.layers
    }

    /// Whether the pictures are those of windows that are open now. Otherwise
    /// they are a memory: paint them dimmed.
    pub fn is_live(&self) -> bool {
        self.live
    }

    /// The window on top, which has the keyboard. `None` while the pictures
    /// are a memory: input must not reach whatever is there next.
    pub fn front(&self) -> Option<&Arc<Shown>> {
        self.layers.last().filter(|_| self.live)
    }

    /// The live window under a point of the app's window, and the point as the
    /// host counts it.
    pub fn hit(&self, fit: &Fit, at: Point) -> Option<(&Arc<Shown>, Point)> {
        let layers = self.layers.iter().filter(|_| self.live).rev();
        layers
            .filter_map(|shown| {
                let placement = Placement::new(fit, shown.scene());
                Some((shown, placement.to_host(at)?))
            })
            .next()
    }

    /// The title of the window that fills the surface, or of the front one.
    pub fn title(&self) -> Option<&str> {
        let win = self.layers.first().filter(|_| self.live)?.window();
        let window = self.windows.iter().find(|window| window.win == win)?;
        Some(&window.title)
    }
}

fn is_open(windows: &[OpenWindow], win: u32) -> bool {
    windows.iter().any(|window| window.win == win)
}

#[cfg(test)]
#[path = "screen_tests.rs"]
mod tests;
