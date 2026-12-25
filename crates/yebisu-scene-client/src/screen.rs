//! Which pictures are on the screen: the newest ones of the windows that the
//! host shows, or the last ones there were while nothing newer has come.

use std::{collections::BTreeMap, sync::Arc};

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
    live: bool,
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
        let open = |win: u32| self.windows.iter().any(|window| window.win == win);
        self.frames.retain(|win, shown| {
            if !open(*win) {
                // It may stay on the screen as a memory, and no newer frame
                // of its window will speak for it.
                shown.painted();
            }
            open(*win)
        });
        for shown in frames.into_iter().filter(|shown| open(shown.window())) {
            if let Some(old) = self.frames.get(&shown.window()) {
                shown.replaces(old);
            }
            self.frames.insert(shown.window(), Arc::new(shown));
        }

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
        self.live = !layers.is_empty() && status.is_connected();
        if !layers.is_empty() {
            self.layers = layers.iter().map(|(_, shown)| Arc::clone(shown)).collect();
        }
        events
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
