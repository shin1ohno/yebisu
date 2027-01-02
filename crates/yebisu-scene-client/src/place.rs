//! Where the remote window goes on the surface, and how points and rectangles
//! translate. Painting, touch, the caret and VoiceOver use the same
//! [`Placement`], so they cannot disagree.

use std::time::{Duration, Instant};

use yebisu_scene_wire::{Area, Scene, Viewport, limits::MAX_WINDOW_SIDE};

use crate::Point;

/// A remote window smaller than this in either direction is no use. The app
/// then keeps the size it had.
const MIN_SIDE: f32 = 120.0;
/// Edges that miss a device pixel by less than this are rounding errors.
const ROUNDING: f32 = 0.01;

/// Insets from the edges of the window, in points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Insets {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

/// What surrounds the remote window, in points of the app's window.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Surroundings {
    pub width: f32,
    pub height: f32,
    /// Device pixels per point.
    pub scale: f32,
    pub safe_area: Insets,
    /// The app's own bar, along the top of the safe area.
    pub bar: f32,
    /// A keyboard docked along the bottom, measured from the bottom edge of the
    /// window. Pass 0 for a floating one: it must not resize the window.
    pub keyboard: f32,
}

/// A rectangle in points of the app's window.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bounds {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// The place for the remote window, and the size to ask the host for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    /// Its edges are on whole device pixels, or every quad would be blurred or
    /// moved by the painter's rounding.
    pub bounds: Bounds,
    pub viewport: Viewport,
}

impl Surroundings {
    /// `None` when too little is left.
    pub fn fit(&self) -> Option<Fit> {
        let Self {
            width,
            height,
            scale,
            safe_area,
            bar,
            keyboard,
        } = *self;
        let low = |point: f32| (point.max(0.0) * scale - ROUNDING).ceil();
        let high = |point: f32| (point * scale + ROUNDING).floor();
        let left = low(safe_area.left);
        let top = low(safe_area.top.max(0.0) + bar.max(0.0));
        let right = high(width - safe_area.right.max(0.0));
        let bottom = high(height - safe_area.bottom.max(keyboard).max(0.0));
        let pixels = [right - left, bottom - top];
        // Not a number fails here too, but `min` would hide it.
        if !pixels.iter().all(|side| *side >= MIN_SIDE * scale) {
            return None;
        }
        let [wide, high] = pixels.map(|side| side.min(MAX_WINDOW_SIDE.into()));
        let viewport = Viewport {
            width: wide as u16,
            height: high as u16,
            scale,
        };
        viewport.check().ok()?;
        Some(Fit {
            bounds: Bounds {
                x: left / scale,
                y: top / scale,
                width: wide / scale,
                height: high / scale,
            },
            viewport,
        })
    }
}

/// Where one picture is painted.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub bounds: Bounds,
    /// Points of the app per device pixel of the picture.
    per_pixel: f32,
    /// Device pixels of the picture per logical point of the host.
    scale: f32,
}

impl Placement {
    /// A picture of the asked size fills `fit`. One of another size, an old one
    /// during a resize or a smaller window, is centred, and shrunk if it is
    /// larger; it is never enlarged.
    pub fn new(fit: &Fit, scene: &Scene) -> Self {
        let room = fit.bounds;
        let own = 1.0 / scene.scale;
        let [wide, high] = [scene.width, scene.height].map(f32::from);
        let shrunk = (room.width / wide).min(room.height / high);
        let per_pixel = own.min(shrunk);
        let [width, height] = [wide, high].map(|side| side * per_pixel);
        let device = fit.viewport.scale;
        let centred = |start: f32, room: f32, side: f32| {
            let pixels = ((start + (room - side).max(0.0) / 2.0) * device).round();
            pixels / device
        };
        Self {
            bounds: Bounds {
                x: centred(room.x, room.width, width),
                y: centred(room.y, room.height, height),
                width,
                height,
            },
            per_pixel,
            scale: scene.scale,
        }
    }

    /// A point of the app's window as the host counts it. `None` outside the
    /// picture.
    pub fn to_host(&self, at: Point) -> Option<Point> {
        let Bounds {
            x,
            y,
            width,
            height,
        } = self.bounds;
        let inside = at.x >= x && at.x < x + width && at.y >= y && at.y < y + height;
        inside.then(|| self.to_host_anywhere(at))
    }

    /// The same for a drag that has left the picture.
    pub fn to_host_anywhere(&self, at: Point) -> Point {
        let points = |value: f32, start: f32| (value - start) / self.per_pixel / self.scale;
        Point {
            x: points(at.x, self.bounds.x),
            y: points(at.y, self.bounds.y),
        }
    }

    /// Scroll steps and other distances.
    pub fn distance_to_host(&self, distance: f32) -> f32 {
        distance / self.per_pixel / self.scale
    }

    /// A rectangle of the picture, such as the caret, a region or a line of
    /// text, in the app's window.
    pub fn to_window(&self, area: Area) -> Bounds {
        let [x, y, width, height] =
            [area.x, area.y, area.w, area.h].map(|side| f32::from(side) * self.per_pixel);
        Bounds {
            x: self.bounds.x + x,
            y: self.bounds.y + y,
            width,
            height,
        }
    }

    /// Points of the app per device pixel of the picture.
    pub fn per_pixel(&self) -> f32 {
        self.per_pixel
    }
}

/// Holds back a value until it stops changing. Every size costs the host a
/// whole picture, and a window that is being resized has sixty a second.
#[derive(Clone, Copy, Debug)]
pub struct Settled<T> {
    calm: Duration,
    last: Option<T>,
    next: Option<(T, Instant)>,
}

impl<T: Copy + PartialEq> Settled<T> {
    /// `calm` is how long a value must stay the same.
    pub fn new(calm: Duration) -> Self {
        Self {
            calm,
            last: None,
            next: None,
        }
    }

    /// Call with the present value as often as it is known. Returns it once
    /// when it has settled; the very first one at once.
    pub fn offer(&mut self, value: T, now: Instant) -> Option<T> {
        if self.last.is_none() {
            self.last = Some(value);
            return Some(value);
        }
        if self.last == Some(value) {
            self.next = None;
            return None;
        }
        match self.next {
            Some((next, since)) if next == value => {
                if now.saturating_duration_since(since) < self.calm {
                    return None;
                }
                self.next = None;
                self.last = Some(value);
                Some(value)
            }
            _ => {
                self.next = Some((value, now));
                None
            }
        }
    }

    /// When to call [`offer`](Self::offer) again although nothing changed.
    pub fn due(&self) -> Option<Instant> {
        self.next.map(|(_, since)| since + self.calm)
    }
}
