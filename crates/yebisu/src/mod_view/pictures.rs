//! The pictures of one mod region: fetched and decoded on background
//! threads, and held only while something draws them.
//!
//! A mod that shows live frames publishes a new picture 30 times a second.
//! The picture a node showed stays until the next one is decoded, so there is
//! no blank frame between them, and is given back at once after that.
mod cost;
mod decode;
mod frames;
mod measure;
mod resample;

pub(crate) use {decode::Variant, resample::Fit};
#[cfg(test)]
pub(crate) use {
    frames::{Frames, MAX_SCENE_BYTES},
    resample::resample,
};

use super::{
    Scene, fixtures,
    scene::{Asset, Picture, Source as Publisher},
};
use crate::motion::Moving;
use decode::{Source, VECTOR_SIDE};
#[cfg(not(test))]
use frames::{Frames, MAX_SCENE_BYTES};
use gpui::{
    AnyElement, App, Bounds, Pixels, RenderImage, Size, SvgRenderer, Window, canvas, point,
    prelude::*, px, size,
};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    fmt,
    rc::Rc,
    sync::{Arc, Weak},
    time::Duration,
};
use yebisu_mod_wire::{AssetKind, limits};

/// The pictures one view may show; the others are placeholders.
const PICTURES: usize = 64;
/// The pixels that may stay for a while in the place of the next picture.
const STAND_IN_PIXELS: usize = limits::ASSETS_PIXELS / 2;
/// The sizes and colours one picture is kept in.
const RENDITIONS: usize = 8;
/// A rendition of a part ends on a multiple of this, in device pixels, so a
/// picture that is moved a little needs no new one.
const TILE: u32 = 256;
/// The largest rendition, and all of one view together: four times the
/// largest iPad screen.
const RENDITION_PIXELS: u64 = 24_000_000;
/// The renditions made at once.
const MAKING: usize = 2;

/// Why a picture is not there.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Error {
    #[error("the picture did not arrive: {0}")]
    Fetch(#[from] super::Error),
    #[error("the picture cannot be read: {0}")]
    Decode(#[source] image::ImageError),
    #[error("the SVG cannot be read")]
    Vector,
    #[error("the SVG names a file")]
    Files,
    #[error("the SVG is nested too deeply or has too many elements")]
    Large,
    #[error("the picture has another size than its manifest says")]
    Size,
}
pub(crate) type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
thread_local! {
    /// The frames of animations painted on this thread.
    pub(super) static PAINTED: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
}

/// Gets the bytes of a picture from the mod's runner, never from an address.
type Fetch = fn(&Asset) -> super::Result<Vec<u8>>;

/// What a node's place shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shown {
    Picture,
    Coming,
    Missing,
}

/// The clones share one store.
#[derive(Clone)]
pub(crate) struct Pictures(Rc<RefCell<Store>>);

struct Store {
    /// The scene the nodes are of.
    scene: Weak<Scene>,
    publisher: Option<Publisher>,
    nodes: BTreeMap<usize, Held>,
    /// By digest.
    entries: BTreeMap<String, Entry>,
    /// Transfers under way.
    loading: usize,
    /// The pixels of each rendition under way.
    making: Vec<u64>,
    /// Counts the drawn frames.
    frame: u64,
    /// Textures nothing draws any more.
    gone: Vec<Arc<RenderImage>>,
    fetch: Fetch,
}

/// What one node shows, by digest.
#[derive(Default)]
struct Held {
    current: String,
    shown: Option<String>,
    /// Pictures that may still come, the oldest first and `current` last.
    wanted: Vec<String>,
}

struct Entry {
    asset: Asset,
    state: State,
    renditions: Vec<Rendition>,
    /// A rendition is being made.
    working: bool,
}

enum State {
    Waiting,
    Loading,
    Ready(Source),
    Failed,
}

struct Rendition {
    variant: Variant,
    image: Arc<RenderImage>,
    /// The last frame that drew it.
    used: u64,
}

impl Rendition {
    fn pixels(&self) -> u64 {
        self.variant.fit.pixels()
    }
}

/// A decoded picture, in the sizes the one before it was drawn.
pub(crate) struct Decoded {
    source: Source,
    renditions: Vec<(Variant, Arc<RenderImage>)>,
}

impl Decoded {
    /// Reads `bytes`, an animation's frames in at most `room` bytes.
    pub(crate) fn read(
        asset: &Asset,
        bytes: &[u8],
        (variants, room): (&[Variant], usize),
        vectors: &SvgRenderer,
    ) -> Result<Self> {
        let source = Source::read(&asset.manifest, bytes, room, vectors)?;
        let render = |&variant: &Variant| Some((variant, source.render(variant, vectors).ok()?));
        let renditions = variants.iter().filter_map(render).collect();
        Ok(Self { source, renditions })
    }

    /// The longest side of each size, as it was drawn.
    #[cfg(test)]
    pub(crate) fn sides(&self) -> Vec<u32> {
        let sizes = self.renditions.iter().map(|(_, image)| image.size(0));
        sizes
            .map(|size| u32::from(size.width.max(size.height)))
            .collect()
    }
}

impl Entry {
    fn textures(self) -> impl Iterator<Item = Arc<RenderImage>> {
        let source = match self.state {
            State::Ready(source) => source.texture().cloned(),
            _ => None,
        };
        source
            .into_iter()
            .chain(self.renditions.into_iter().map(|rendition| rendition.image))
    }

    fn is_ready(&self) -> bool {
        matches!(self.state, State::Ready(_))
    }
}

impl Default for Pictures {
    fn default() -> Self {
        Self::from(fixtures::fetch as Fetch)
    }
}

impl From<Fetch> for Pictures {
    fn from(fetch: Fetch) -> Self {
        Self(Rc::new(RefCell::new(Store {
            scene: Weak::new(),
            publisher: None,
            nodes: BTreeMap::new(),
            entries: BTreeMap::new(),
            loading: 0,
            making: Vec::new(),
            frame: 0,
            gone: Vec::new(),
            fetch,
        })))
    }
}

impl fmt::Debug for Pictures {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Pictures")
    }
}

impl Pictures {
    /// Goes over to the pictures of `scene`; each frame says which it draws.
    pub(crate) fn follow(&self, scene: &Arc<Scene>) {
        let mut store = self.0.borrow_mut();
        store.frame += 1;
        if !store.scene.ptr_eq(&Arc::downgrade(scene)) {
            store.follow(scene);
        }
    }

    pub(crate) fn shown(&self, node: usize) -> Shown {
        let store = self.0.borrow();
        let Some(held) = store.nodes.get(&node) else {
            return Shown::Missing;
        };
        let failed = |entry: &Entry| matches!(entry.state, State::Failed);
        if held.shown.is_some() {
            Shown::Picture
        } else if store.entries.get(&held.current).is_none_or(failed) {
            Shown::Missing
        } else {
            Shown::Coming
        }
    }

    /// The bytes for `digest` were decoded, or never will be.
    pub(crate) fn arrived(&self, digest: &str, decoded: Result<Decoded>) {
        self.0.borrow_mut().arrived(digest, decoded);
    }

    /// Lets go of every picture: nothing draws them now. The next frame with
    /// a scene starts anew.
    pub(crate) fn release(&self, window: &mut Window) {
        let mut store = self.0.borrow_mut();
        store.scene = Weak::new();
        store.nodes.clear();
        store.sweep();
        store.give_back(window);
    }

    /// Asks for the pictures that are not here, as many at once as the wire
    /// allows, and gives back the textures nothing draws any more.
    pub(super) fn load(&self, window: &mut Window, cx: &App) {
        let mut store = self.0.borrow_mut();
        store.give_back(window);
        let fetch = store.fetch;
        while store.loading < limits::ASSET_TRANSFERS_COPY {
            let Some((digest, asset, variants)) = store.next() else {
                break;
            };
            let room = store.animation_room(&digest);
            store.loading += 1;
            let vectors = cx.svg_renderer();
            let decoded = cx.background_executor().spawn(async move {
                let bytes = fetch(&asset)?;
                Decoded::read(&asset, &bytes, (&variants[..], room), &vectors)
            });
            let pictures = self.clone();
            window
                .spawn(cx, async move |cx| {
                    let decoded = decoded.await;
                    {
                        let mut store = pictures.0.borrow_mut();
                        store.loading = store.loading.saturating_sub(1);
                        store.arrived(&digest, decoded);
                    }
                    // The window may be gone; nothing to draw then.
                    let _ = cx.update(|window, _| window.refresh());
                })
                .detach();
        }
    }

    /// What `node` shows, if it plays.
    fn frames(&self, node: usize) -> Option<Frames> {
        let store = self.0.borrow();
        let digest = store.nodes.get(&node)?.shown.as_ref()?;
        match &store.entries.get(digest)?.state {
            State::Ready(Source::Playing(frames)) => Some(frames.clone()),
            _ => None,
        }
    }

    pub(super) fn plays(&self, node: usize) -> bool {
        self.frames(node).is_some()
    }

    /// What `node` shows, as large as its place allows, `ms` after an
    /// animation began.
    pub(super) fn element(&self, node: usize, picture: Picture, ms: f64) -> AnyElement {
        let pictures = self.clone();
        canvas(
            |_, _, _| {},
            move |bounds, _, window, cx| pictures.paint((node, ms), &picture, bounds, window, cx),
        )
        .size_full()
        .into_any_element()
    }

    /// Paints what `node` shows into `bounds`, whole and in its own
    /// proportions, `ms` after an animation began.
    pub(super) fn paint(
        &self,
        (node, ms): (usize, f64),
        picture: &Picture,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &App,
    ) {
        let mut store = self.0.borrow_mut();
        let frame = store.frame;
        let Some(digest) = store.nodes.get(&node).and_then(|held| held.shown.clone()) else {
            return;
        };
        let Some(entry) = store.entries.get(&digest) else {
            return;
        };
        let whole = contained(bounds, entry.asset.size());
        if let State::Ready(Source::Playing(frames)) = &entry.state {
            let (index, _) = frames.at(ms);
            draw_frame(frames.image.clone(), index, whole, window);
            #[cfg(test)]
            PAINTED.with(|painted| painted.borrow_mut().push(index));
            return;
        }
        let scale = window.scale_factor();
        let is_vector = entry.asset.manifest.kind == AssetKind::Svg;
        let Some(fit) = fit(whole, window.content_mask().bounds, scale, is_vector) else {
            return;
        };
        let ink = picture.inked.then(|| {
            // The text colour here, with the hover style of what is around.
            u32::from(gpui::Rgba::from(window.text_style().color))
        });
        let variant = Variant {
            fit,
            pixelated: picture.pixelated,
            ink,
        };
        if let Some(plain) = entry.plain(variant) {
            draw(plain, whole, window);
            return;
        }
        let made = entry.renditions.iter().any(|it| it.variant == variant);
        let wanted = !made && !entry.working && entry.has_room(frame);
        let room = wanted && store.make_room(fit.pixels());
        let Some(entry) = store.entries.get_mut(&digest) else {
            return;
        };
        let mut job = None;
        if room && let State::Ready(source) = &entry.state {
            job = Some(source.clone());
            entry.working = true;
        }
        // Until it is made, the nearest there is.
        let nearest = entry.renditions.iter_mut().max_by_key(|it| {
            let same_ink = it.variant.ink == ink;
            (it.variant == variant, same_ink, it.used)
        });
        if let Some(rendition) = nearest {
            rendition.used = frame;
            let place = placed(whole, rendition.variant.fit, scale);
            draw(rendition.image.clone(), place, window);
        } else if let State::Ready(Source::Pixels(image)) = &entry.state
            && ink.is_none()
        {
            draw(image.clone(), whole, window);
        }
        if job.is_some() {
            store.making.push(fit.pixels());
        }
        drop(store);
        if let Some(source) = job {
            self.make(digest, source, variant, window, cx);
        }
    }

    fn make(&self, digest: String, source: Source, variant: Variant, window: &Window, cx: &App) {
        let vectors = cx.svg_renderer();
        let made = cx
            .background_executor()
            .spawn(async move { source.render(variant, &vectors) });
        let pictures = self.clone();
        window
            .spawn(cx, async move |cx| {
                let made = made.await;
                pictures.0.borrow_mut().made(&digest, variant, made);
                // The window may be gone; nothing to draw then.
                let _ = cx.update(|window, _| window.refresh());
            })
            .detach();
    }

    /// The decoded pictures held, and the textures of all their sizes.
    #[cfg(test)]
    pub(crate) fn held(&self) -> (usize, usize) {
        let store = self.0.borrow();
        let ready = store.entries.values().filter(|entry| entry.is_ready());
        let renditions = store.entries.values().map(|entry| entry.renditions.len());
        (ready.count(), renditions.sum())
    }

    /// The pixels of all sizes the pictures are kept in.
    #[cfg(test)]
    pub(crate) fn pixels(&self) -> u64 {
        let store = self.0.borrow();
        let renditions = store.entries.values().flat_map(|entry| &entry.renditions);
        renditions.map(Rendition::pixels).sum()
    }

    /// What an animation `digest` could still take.
    #[cfg(test)]
    pub(crate) fn animation_room(&self, digest: &str) -> usize {
        self.0.borrow().animation_room(digest)
    }

    /// The digest of the picture `node` shows.
    #[cfg(test)]
    pub(crate) fn digest(&self, node: usize) -> Option<String> {
        self.0.borrow().nodes.get(&node)?.shown.clone()
    }

    /// How the picture of `node` was made, the last drawn first.
    #[cfg(test)]
    pub(crate) fn variants(&self, node: usize) -> Vec<Variant> {
        let store = self.0.borrow();
        let shown = store.nodes.get(&node).and_then(|held| held.shown.as_ref());
        let entry = shown.and_then(|digest| store.entries.get(digest));
        let mut made: Vec<_> = entry.into_iter().flat_map(|it| &it.renditions).collect();
        made.sort_by_key(|it| std::cmp::Reverse(it.used));
        made.into_iter().map(|it| it.variant).collect()
    }
}

impl Entry {
    /// The picture itself, where drawing it at `variant` loses nothing.
    fn plain(&self, variant: Variant) -> Option<Arc<RenderImage>> {
        let State::Ready(Source::Pixels(image)) = &self.state else {
            return None;
        };
        let own = image.size(0);
        let own = (u32::from(own.width), u32::from(own.height));
        let fit = variant.fit;
        let shrinks = fit.width < own.0 || fit.height < own.1;
        let same = (fit.width, fit.height) == own;
        let huge = fit.pixels() > RENDITION_PIXELS;
        let smooth = !shrinks && !variant.pixelated;
        (variant.ink.is_none() && (same || smooth || huge)).then(|| image.clone())
    }

    /// Whether one more rendition fits, or one that this frame and the last
    /// did not draw can go.
    fn has_room(&self, frame: u64) -> bool {
        self.renditions.len() < RENDITIONS || self.idle(frame).is_some()
    }

    fn idle(&self, frame: u64) -> Option<usize> {
        let oldest = self.renditions.iter().enumerate();
        let (at, oldest) = oldest.min_by_key(|(_, it)| it.used)?;
        (oldest.used + 1 < frame).then_some(at)
    }
}

impl Store {
    fn give_back(&mut self, window: &mut Window) {
        for image in self.gone.drain(..) {
            // The only failure is a texture that was never uploaded.
            let _ = window.drop_image(image);
        }
    }

    /// Whether a rendition of `pixels` can be made now. The oldest ones that
    /// this frame and the last did not draw go for it.
    fn make_room(&mut self, pixels: u64) -> bool {
        if self.making.len() >= MAKING {
            return false;
        }
        loop {
            let renditions = self.entries.values().flat_map(|entry| &entry.renditions);
            let held: u64 = renditions.map(Rendition::pixels).sum();
            if held + self.making.iter().sum::<u64>() + pixels <= RENDITION_PIXELS {
                return true;
            }
            let frame = self.frame;
            let oldest = self.entries.values_mut().filter_map(|entry| {
                let at = entry.idle(frame)?;
                Some((entry.renditions.get(at)?.used, at, entry))
            });
            let Some((_, at, entry)) = oldest.min_by_key(|(used, ..)| *used) else {
                return false;
            };
            self.gone.push(entry.renditions.swap_remove(at).image);
        }
    }

    fn follow(&mut self, scene: &Arc<Scene>) {
        let mut before = std::mem::take(&mut self.nodes);
        if self.publisher.as_ref() != Some(&scene.source) {
            before.clear();
            self.publisher = Some(scene.source.clone());
        }
        self.scene = Arc::downgrade(scene);
        let named = |node: &super::SceneNode| node.look.picture.as_ref()?.asset.clone();
        let assets: Vec<(usize, Asset)> = (0..)
            .zip(&scene.nodes)
            .filter_map(|(index, node)| Some((index, named(node)?)))
            .collect();
        let mut here = BTreeSet::new();
        let mut stand_ins = 0;
        for (index, asset) in &assets {
            let digest = asset.digest();
            if !here.contains(digest) && here.len() == PICTURES {
                continue;
            }
            here.insert(digest.to_owned());
            let entry = self.entries.entry(digest.to_owned());
            let entry = entry.or_insert_with(|| Entry {
                asset: asset.clone(),
                state: State::Waiting,
                renditions: Vec::new(),
                working: false,
            });
            let ready = entry.is_ready();
            self.nodes.insert(
                *index,
                Held {
                    current: digest.to_owned(),
                    shown: ready.then(|| digest.to_owned()),
                    wanted: Vec::new(),
                },
            );
        }
        for (index, held) in &mut self.nodes {
            if held.shown.is_some() {
                continue;
            }
            if let Some(old) = before.remove(index) {
                // One that is still in the view elsewhere was moved, not
                // replaced.
                let replaced = old.shown.filter(|digest| !here.contains(digest));
                let pixels = replaced.as_ref().and_then(|digest| {
                    let manifest = &self.entries.get(digest)?.asset.manifest;
                    Some(manifest.width * manifest.height)
                });
                stand_ins += pixels.unwrap_or_default();
                if stand_ins <= STAND_IN_PIXELS {
                    held.shown = replaced;
                }
                // What is on its way may still be the next to show.
                held.wanted = old.wanted;
                held.wanted.retain(|digest| {
                    let state = self.entries.get(digest).map(|entry| &entry.state);
                    *digest != held.current && matches!(state, Some(State::Loading))
                });
            }
            held.wanted.push(held.current.clone());
        }
        self.sweep();
    }

    /// Lets go of what no node shows or waits for.
    fn sweep(&mut self) {
        let mut used = BTreeSet::new();
        for held in self.nodes.values() {
            used.extend(held.shown.iter().chain(&held.wanted));
            used.insert(&held.current);
        }
        let (kept, gone) = std::mem::take(&mut self.entries)
            .into_iter()
            .partition(|(digest, _)| used.contains(digest));
        self.entries = kept;
        let gone: BTreeMap<String, Entry> = gone;
        self.gone
            .extend(gone.into_values().flat_map(Entry::textures));
    }

    /// The next picture to fetch, and how the one before it is drawn.
    fn next(&mut self) -> Option<(String, Asset, Vec<Variant>)> {
        let waits = |entry: &&mut Entry| matches!(entry.state, State::Waiting);
        let entry = self.entries.values_mut().find(waits)?;
        entry.state = State::Loading;
        let asset = entry.asset.clone();
        let digest = asset.digest().to_owned();
        let of = |held: &&Held| held.current == digest;
        let before = self.nodes.values().find(of)?.shown.as_ref();
        let before = before.and_then(|digest| self.entries.get(digest));
        let last = before.map(|entry| entry.renditions.iter().map(|it| it.used).max());
        let variants = before
            .into_iter()
            .flat_map(|entry| &entry.renditions)
            .filter(|it| Some(Some(it.used)) == last)
            .map(|it| it.variant)
            .take(2)
            .collect();
        Some((digest, asset, variants))
    }

    /// What the other animations of the view leave for the frames of
    /// `digest`. One on its way may take all it can.
    fn animation_room(&self, digest: &str) -> usize {
        let taken = |entry: &Entry| match &entry.state {
            State::Ready(Source::Playing(frames)) => frames.bytes(),
            State::Loading
                if matches!(entry.asset.manifest.kind, AssetKind::Gif | AssetKind::WebP) =>
            {
                frames::MAX_BYTES
            }
            _ => 0,
        };
        let others = self.entries.iter().filter(|(other, _)| *other != digest);
        let taken: usize = others.map(|(_, entry)| taken(entry)).sum();
        MAX_SCENE_BYTES.saturating_sub(taken)
    }

    fn arrived(&mut self, digest: &str, decoded: Result<Decoded>) {
        let Some(entry) = self.entries.get_mut(digest) else {
            return;
        };
        let ready = decoded.is_ok();
        // It can arrive twice, or fail after it was drawn.
        let state = std::mem::replace(&mut entry.state, State::Failed);
        if let State::Ready(source) = state {
            self.gone.extend(source.texture().cloned());
        }
        let before = entry.renditions.drain(..);
        self.gone.extend(before.map(|rendition| rendition.image));
        entry.state = match decoded {
            Ok(decoded) => {
                let used = self.frame;
                let kept = decoded.renditions.into_iter();
                entry.renditions = kept
                    .map(|(variant, image)| Rendition {
                        variant,
                        image,
                        used,
                    })
                    .collect();
                State::Ready(decoded.source)
            }
            Err(_) => State::Failed,
        };
        for held in self.nodes.values_mut() {
            if !ready && held.shown.as_deref() == Some(digest) {
                held.shown = None;
            }
            let Some(at) = held.wanted.iter().position(|wanted| wanted == digest) else {
                continue;
            };
            if ready {
                // The ones before it are older than what is shown now.
                held.wanted.drain(..=at);
                held.shown = Some(digest.to_owned());
            } else {
                held.wanted.remove(at);
                if held.wanted.is_empty() {
                    // The old picture would say something that is not so.
                    held.shown = None;
                }
            }
        }
        self.sweep();
    }

    fn made(&mut self, digest: &str, variant: Variant, made: Result<Arc<RenderImage>>) {
        let used = self.frame;
        let pixels = variant.fit.pixels();
        if let Some(at) = self.making.iter().position(|it| *it == pixels) {
            self.making.swap_remove(at);
        }
        let Some(entry) = self.entries.get_mut(digest) else {
            return;
        };
        entry.working = false;
        match made {
            Ok(image) => {
                if entry.renditions.len() >= RENDITIONS
                    && let Some(at) = entry.idle(used + 1)
                {
                    self.gone.push(entry.renditions.swap_remove(at).image);
                }
                entry.renditions.push(Rendition {
                    variant,
                    image,
                    used,
                });
            }
            Err(error) => self.arrived(digest, Err(error)),
        }
    }
}

fn draw(image: Arc<RenderImage>, place: Bounds<Pixels>, window: &mut Window) {
    draw_frame(image, 0, place, window);
}

fn draw_frame(image: Arc<RenderImage>, frame: usize, place: Bounds<Pixels>, window: &mut Window) {
    // An error is a texture the GPU has no room for: the place stays empty.
    let _ = window.paint_image(place, place, Default::default(), image, frame, false);
}

/// The picture of `node`, which plays, in the motion layer.
pub(super) struct Playing {
    pub(super) pictures: Pictures,
    pub(super) node: usize,
    pub(super) picture: Picture,
}

impl Moving for Playing {
    fn draw(&self, _: Size<Pixels>, ms: f64, _: &mut Window, _: &mut App) -> AnyElement {
        self.pictures.element(self.node, self.picture.clone(), ms)
    }

    fn next(&self, ms: f64) -> Duration {
        let left = self
            .pictures
            .frames(self.node)
            .map(|frames| frames.at(ms).1);
        // Never zero, which would be the display's next frame.
        Duration::from_secs_f64(left.unwrap_or(f64::MAX).clamp(1., 60_000.) / 1000.)
    }
}

/// The largest place in `bounds` with the proportions of `own`, in the middle.
fn contained(bounds: Bounds<Pixels>, own: (f32, f32)) -> Bounds<Pixels> {
    let (width, height) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let scale = (width / own.0.max(1.)).min(height / own.1.max(1.));
    let drawn = size(px(own.0 * scale), px(own.1 * scale));
    let rest = bounds.size - drawn;
    Bounds::new(
        bounds.origin + point(rest.width / 2., rest.height / 2.),
        drawn,
    )
}

/// The device pixels of `whole` that `mask` lets through, a little more of
/// them; `None` when none do. A vector is always drawn whole.
fn fit(whole: Bounds<Pixels>, mask: Bounds<Pixels>, scale: f32, vector: bool) -> Option<Fit> {
    let seen = whole.intersect(&mask);
    if seen.size.width <= px(0.) || seen.size.height <= px(0.) {
        return None;
    }
    let side = |points: Pixels| ((f32::from(points) * scale).round() as u32).max(1);
    let (width, height) = (side(whole.size.width), side(whole.size.height));
    if vector {
        let shrink = (VECTOR_SIDE as f32 / width.max(height) as f32).min(1.);
        let side = |side: u32| ((side as f32 * shrink) as u32).max(1);
        let (width, height) = (side(width), side(height));
        return Some(Fit {
            width,
            height,
            x: 0,
            y: 0,
            w: width,
            h: height,
        });
    }
    let part = |start: Pixels, long: Pixels, whole: u32| {
        let start = (f32::from(start) * scale).floor().max(0.) as u32;
        let end = start.saturating_add((f32::from(long) * scale).ceil() as u32 + 1);
        let start = (start / TILE * TILE).min(whole.saturating_sub(1));
        let end = end.div_ceil(TILE).saturating_mul(TILE).min(whole);
        (start, end - start)
    };
    let from = seen.origin - whole.origin;
    let (x, w) = part(from.x, seen.size.width, width);
    let (y, h) = part(from.y, seen.size.height, height);
    Some(Fit {
        width,
        height,
        x,
        y,
        w,
        h,
    })
}

/// Where a rendition of `fit` goes when the picture is drawn at `whole`. At
/// its own size each of its pixels is one of the screen's.
fn placed(whole: Bounds<Pixels>, fit: Fit, scale: f32) -> Bounds<Pixels> {
    let part = |origin: Pixels, long: Pixels, all: u32, at: u32, len: u32| {
        let start = (f32::from(origin) * scale).round();
        let step = (f32::from(long) * scale).round().max(1.) / all as f32;
        (
            px((start + at as f32 * step) / scale),
            px(len as f32 * step / scale),
        )
    };
    let (x, w) = part(whole.origin.x, whole.size.width, fit.width, fit.x, fit.w);
    let (y, h) = part(whole.origin.y, whole.size.height, fit.height, fit.y, fit.h);
    Bounds::new(point(x, y), size(w, h))
}
