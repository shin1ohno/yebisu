//! What a run leaves for fitting the person (`scripts/ux-lab/fit.py`): every
//! touch as the comparison page records it, and a film of the screen as the
//! iPad's own recorder would make it (`scripts/ux-lab/recording.py` reads it).
//! A run that asks for neither has neither, and is the same run.
use super::{
    fleet::{Happened, Phase},
    person::{self, Rect},
    world::World,
};
use gpui::{Pixels, Point};
use serde_json::{Value, json};
use std::{
    fmt::Write as _,
    fs::File,
    hash::{DefaultHasher, Hash as _, Hasher as _},
    io::Write as _,
};

/// A finger that travelled this far scrolls: the page's own rule, points.
const TAP: f32 = 10.0;
/// Frames of the app for one frame of the film: 30 a second.
const EVERY: u32 = 2;
/// A shown touch: its radius in points and how long it fades, as the common
/// in-app touch viewers draw it.
const DOT: f32 = 22.0;
const FADE: f64 = 0.2;
/// How long a key of the software keyboard stays dark after a press.
const DARK: f64 = 0.1;

fn ms(seconds: f64) -> i64 {
    (seconds * 1000.0).round() as i64
}

/// One contact: when it began, where, and the control it met.
#[derive(Clone, Debug)]
struct Touch {
    at: f64,
    kind: &'static str,
    place: Option<(f32, f32)>,
    name: String,
}

/// The touches of one run, on the fleet's clock.
pub(crate) struct Trace {
    world: World,
    touches: Vec<Touch>,
}

impl Trace {
    pub(crate) fn new(world: World) -> Self {
        Self {
            world,
            touches: Vec::new(),
        }
    }

    pub(super) fn down(&mut self, at: Point<Pixels>, name: Option<String>) {
        self.touches.push(Touch {
            at: self.world.now(),
            kind: "tap",
            place: Some((at.x.into(), at.y.into())),
            name: name.unwrap_or_default(),
        });
    }

    pub(super) fn moved(&mut self, to: Point<Pixels>) {
        if let Some(touch) = self.touches.last_mut()
            && let Some((x, y)) = touch.place
            && (f32::from(to.x) - x).hypot(f32::from(to.y) - y) > TAP
        {
            touch.kind = "scroll";
        }
    }

    /// A key, never which one. One press can reach the app in two calls.
    pub(super) fn key(&mut self) {
        let at = self.world.now();
        if self
            .touches
            .last()
            .is_some_and(|t| t.kind == "key" && at - t.at < 1e-3)
        {
            return;
        }
        self.touches.push(Touch {
            at,
            kind: "key",
            place: None,
            name: String::new(),
        });
    }

    /// `[ms since start, kind, x, y, name]` in order, with the questions and
    /// answers of the fleet's log among them, as the page writes them.
    pub(crate) fn told(&self, start: f64) -> Value {
        let mut all: Vec<(f64, Value)> = self
            .touches
            .iter()
            .filter(|touch| touch.at >= start)
            .map(|touch| {
                let (x, y) = touch.place.unzip();
                let round = |v: Option<f32>| v.map(|v| v.round() as i32);
                let entry = json!([
                    ms(touch.at - start),
                    touch.kind,
                    round(x),
                    round(y),
                    touch.name
                ]);
                (touch.at, entry)
            })
            .collect();
        for entry in self.world.log() {
            let kind = match entry.what {
                Happened::Phase {
                    phase: Phase::Waiting,
                } => "asked",
                Happened::Answered { right: true, .. } => "answered",
                Happened::Answered { right: false, .. } => "answered-wrong",
                _ => continue,
            };
            let who = format!("{}/{}", entry.host, entry.agent);
            let told = json!([ms(entry.at - start), kind, null, null, who]);
            all.push((entry.at, told));
        }
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        all.into_iter().map(|(_, entry)| entry).collect()
    }
}

/// How a job wants its film.
#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(default)]
pub(crate) struct Reel {
    /// Raw RGB frames of one pixel a point, 30 a second: a pipe or a file.
    path: String,
    /// Draws a mark where the finger is, as an app that shows touches does.
    dots: bool,
}

/// The film of a run.
pub(crate) struct Film {
    out: File,
    dots: bool,
    clock: World,
    count: u32,
    /// Where the finger is or was, and when it left.
    finger: Option<((f32, f32), Option<f64>)>,
    /// The key pressed last, and when.
    key: Option<(char, f64)>,
    /// What the last picture was made of, and the app's part of it.
    drawn: (u64, Vec<u8>),
}

/// Tells two drawings apart: taking a picture costs far more than drawing.
pub(super) fn drawing(window: &gpui::Window) -> u64 {
    let scene = window.drawn_scene();
    let mut all = String::new();
    // Writing to a string cannot fail.
    let _ = write!(
        all,
        "{:?}{:?}{:?}{:?}{:?}{:?}{}",
        scene.quads,
        scene.shadows,
        scene.underlines,
        scene.monochrome_sprites,
        scene.subpixel_sprites,
        scene.polychrome_sprites,
        scene.paths.len()
    );
    let mut hasher = DefaultHasher::new();
    all.hash(&mut hasher);
    hasher.finish()
}

/// The software keyboard, which the app itself never draws: the size of the
/// window in points, how much of it is covered now, and its full height.
pub(super) struct Below {
    pub(super) window: (f32, f32),
    pub(super) inset: f32,
    pub(super) height: f32,
}

impl Film {
    pub(crate) fn new(reel: &Reel, clock: World) -> std::io::Result<Self> {
        Ok(Self {
            out: File::options().write(true).create(true).open(&reel.path)?,
            dots: reel.dots,
            clock,
            count: 0,
            finger: None,
            key: None,
            drawn: (0, Vec::new()),
        })
    }

    pub(super) fn finger(&mut self, at: Point<Pixels>, up: bool) {
        let left = up.then(|| self.clock.now());
        self.finger = Some(((at.x.into(), at.y.into()), left));
    }

    pub(super) fn key(&mut self, key: char) {
        self.key = Some((key, self.clock.now()));
    }

    /// The time of this frame of the app, when it is one of the film's.
    pub(super) fn wants(&mut self) -> Option<f64> {
        self.count += 1;
        (self.count % EVERY == 1).then(|| self.clock.now())
    }

    /// Whether the app has drawn something else since the last picture.
    pub(super) fn is_new(&self, drawing: u64) -> bool {
        self.drawn.0 != drawing || self.drawn.1.is_empty()
    }

    /// Takes the app's part of the next pictures, at one pixel a point.
    pub(super) fn draw(&mut self, drawing: u64, picture: &image::RgbaImage) {
        let (width, height) = (picture.width() as usize / 2, picture.height() as usize / 2);
        let row = picture.width() as usize * 4;
        let raw = picture.as_raw();
        let mut frame = vec![0_u8; width * height * 3];
        for (index, pixel) in frame.chunks_exact_mut(3).enumerate() {
            let from = 2 * (index / width) * row + 8 * (index % width);
            for (colour, out) in pixel.iter_mut().enumerate() {
                let four = [0, 4, row, row + 4].map(|at| u16::from(raw[from + at + colour]));
                *out = (four.iter().sum::<u16>() / 4) as u8;
            }
        }
        self.drawn = (drawing, frame);
    }

    /// Writes one picture of the film; `now` is read beforehand, because this
    /// runs outside the simulated clock.
    pub(super) fn show(&mut self, below: &Below, now: f64) -> std::io::Result<()> {
        let mut canvas = Canvas {
            frame: self.drawn.1.clone(),
            width: below.window.0 as u32,
        };
        if below.inset > 0.0 {
            let top = below.window.1 - below.inset;
            canvas.fill(
                Rect::new(0.0, top, below.window.0, below.inset),
                [58, 60, 66],
                1.0,
            );
            for key in ['1', '2', '3', '4', '5', '6', '7', '8', '9', '\n', ' ', '#'] {
                let mut at = person::key_rect(key, below.window, below.height);
                at.y += below.height - below.inset;
                let dark = self
                    .key
                    .is_some_and(|(last, when)| last == key && now - when < DARK);
                canvas.fill(at, if dark { [70, 73, 80] } else { [118, 122, 131] }, 1.0);
            }
        }
        if let Some((at, left)) = self.finger.filter(|_| self.dots) {
            let gone = left.map_or(0.0, |left| (now - left) / FADE);
            canvas.dot(at, 0.55 * (1.0 - gone as f32));
        }
        self.out.write_all(&canvas.frame)
    }
}

struct Canvas {
    frame: Vec<u8>,
    width: u32,
}

impl Canvas {
    fn blend(&mut self, x: u32, y: u32, colour: [u8; 3], alpha: f32) {
        let at = ((y * self.width + x) * 3) as usize;
        let Some(pixel) = self.frame.get_mut(at..at + 3).filter(|_| x < self.width) else {
            return;
        };
        for (was, new) in pixel.iter_mut().zip(colour) {
            *was = (f32::from(*was) * (1.0 - alpha) + f32::from(new) * alpha) as u8;
        }
    }

    fn fill(&mut self, at: Rect, colour: [u8; 3], alpha: f32) {
        for y in at.y.max(0.0) as u32..at.bottom().max(0.0) as u32 {
            for x in at.x.max(0.0) as u32..at.right().max(0.0) as u32 {
                self.blend(x, y, colour, alpha);
            }
        }
    }

    /// A pale disc with a brighter rim.
    fn dot(&mut self, (x, y): (f32, f32), alpha: f32) {
        if alpha <= 0.0 {
            return;
        }
        let reach = DOT as i32 + 1;
        for (dx, dy) in (-reach..=reach).flat_map(|dx| (-reach..=reach).map(move |dy| (dx, dy))) {
            let far = (dx as f32).hypot(dy as f32);
            let (px, py) = (x + dx as f32, y + dy as f32);
            if far > DOT || px < 0.0 || py < 0.0 {
                continue;
            }
            let rim = far > DOT - 2.5;
            let shade = if rim {
                [235, 238, 245]
            } else {
                [150, 175, 215]
            };
            self.blend(px as u32, py as u32, shade, alpha);
        }
    }
}
