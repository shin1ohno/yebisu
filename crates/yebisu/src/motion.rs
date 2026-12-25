//! Small things that keep moving, drawn without building the app again.
//!
//! The app is one view (`Smoke`), and GPUI builds a view and everything above
//! it whenever anything in it asks for a frame. So what moves is drawn by a
//! second view beside it: `MotionRoot` is the window's root, keeps what
//! `Smoke` last drew, and paints `MotionLayer` over it. A step then costs the
//! moving elements alone (issues 30, 1759 and 1837).
//!
//! `Smoke` marks each place with `slot` while it draws; the layer draws into
//! it what `Moving` says for the time. Painted over the whole app, that would
//! show through a sheet or a menu: a slot whose middle something covers is
//! left out, and one that stands in for its place (`Slot::replaces`) is then
//! drawn, still, by `Smoke`. With Reduce Motion, an inactive window or
//! VoiceOver, whose tree needs every node each frame, nothing moves.
use crate::app::Smoke;
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, ContentMask, Context, Entity, Hitbox, HitboxBehavior,
    Pixels, Render, SharedString, StyleRefinement, WeakEntity, Window, canvas, div, prelude::*,
};
use std::{
    cell::RefCell,
    collections::HashSet,
    rc::Rc,
    time::{Duration, Instant},
};

/// What a slot shows `ms` after the moving began, and when it next changes.
pub(crate) trait Moving {
    fn draw(&self, ms: f64, window: &mut Window, cx: &mut App) -> AnyElement;
    /// `Duration::ZERO` is the display's next frame.
    fn next(&self, ms: f64) -> Duration;
}

#[derive(Clone)]
struct Slot {
    key: SharedString,
    bounds: Bounds<Pixels>,
    mask: ContentMask<Pixels>,
    hitbox: Hitbox,
    replaces: bool,
    moving: Rc<dyn Moving>,
}

#[derive(Default)]
struct Shown {
    slots: Vec<Slot>,
    /// Slots something lies over, as of the last frame.
    covered: HashSet<SharedString>,
    /// Slots the last frame was asked about; a new one waits for that when it
    /// only adds to its place.
    known: HashSet<SharedString>,
    /// One clock for all, so that spinners turn together.
    began: Option<Instant>,
    /// A `MotionLayer` draws them; without one everything stays still.
    layer: bool,
}

/// The places that move, shared by `Smoke` and the layer over it.
#[derive(Clone, Default)]
pub(crate) struct Motions(Rc<RefCell<Shown>>);

impl Motions {
    /// `Smoke` begins to draw and will mark its places again.
    pub(crate) fn clear(&self) {
        self.0.borrow_mut().slots.clear();
    }

    /// Whether the layer draws what belongs at `key`, so that its place is
    /// left empty.
    pub(crate) fn takes(&self, key: &SharedString, window: &Window, cx: &App) -> bool {
        let shown = self.0.borrow();
        shown.layer && !shown.covered.contains(key) && allowed(window, cx)
    }

    /// Marks the parent's bounds, for `moving` to be drawn in. With `replaces`
    /// the parent draws nothing there while `takes` says so.
    pub(crate) fn slot(
        &self,
        key: SharedString,
        replaces: bool,
        moving: Rc<dyn Moving>,
    ) -> impl IntoElement + use<> {
        let shown = self.0.clone();
        canvas(
            move |bounds, window, _| {
                let slot = Slot {
                    key,
                    bounds,
                    mask: window.content_mask(),
                    hitbox: window.insert_hitbox(bounds, HitboxBehavior::Normal),
                    replaces,
                    moving,
                };
                shown.borrow_mut().slots.push(slot);
            },
            |_, (), _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    /// Finds what lies over the slots in the frame on screen. Returns whether
    /// a place must be drawn differently by `Smoke` now, and whether any slot
    /// is in sight.
    fn look(&self, window: &Window) -> (bool, bool) {
        let mut shown = self.0.borrow_mut();
        let covered = shown.slots.iter().filter(|slot| {
            let seen = slot.bounds.intersect(&slot.mask.bounds);
            !slot.hitbox.is_hovered_at(seen.center(), window)
        });
        let covered: HashSet<_> = covered.map(|slot| slot.key.clone()).collect();
        let changed = shown.slots.iter().any(|slot| {
            slot.replaces && covered.contains(&slot.key) != shown.covered.contains(&slot.key)
        });
        let in_sight = shown.slots.iter().any(|slot| !covered.contains(&slot.key));
        shown.known = shown.slots.iter().map(|slot| slot.key.clone()).collect();
        shown.covered = covered;
        (changed, in_sight)
    }

    /// The slots to draw, and for how long they have moved.
    fn drawn(&self, now: Instant) -> (Vec<Slot>, f64) {
        let mut shown = self.0.borrow_mut();
        if shown.slots.is_empty() {
            shown.began = None;
        }
        let began = *shown.began.get_or_insert(now);
        let slots = shown.slots.iter().filter(|slot| {
            !shown.covered.contains(&slot.key) && (slot.replaces || shown.known.contains(&slot.key))
        });
        let ms = now.saturating_duration_since(began).as_secs_f64() * 1000.;
        (slots.cloned().collect(), ms)
    }

    /// How long until the first of all slots changes. `None` without a slot.
    fn next(&self, ms: f64) -> Option<Duration> {
        let shown = self.0.borrow();
        shown.slots.iter().map(|slot| slot.moving.next(ms)).min()
    }
}

fn allowed(window: &Window, cx: &App) -> bool {
    window.is_window_active() && !cx.reduce_motion() && !window.is_a11y_active()
}

/// Draws the slots `Smoke` marked, and nothing else, for as long as any is in
/// sight.
pub(crate) struct MotionLayer {
    motions: Motions,
    smoke: WeakEntity<Smoke>,
    /// The step asked for and not come yet.
    waiting: Option<Duration>,
}

impl MotionLayer {
    /// Asks for the next step, unless one as early is on its way.
    fn wait(&mut self, next: Duration, window: &mut Window, cx: &mut Context<Self>) {
        if self.waiting.is_some_and(|waiting| waiting <= next) {
            return;
        }
        self.waiting = Some(next);
        if next.is_zero() {
            let weak = cx.weak_entity();
            window.on_next_frame(move |window, cx| {
                let _ = weak.update(cx, |this, cx| this.step(window, cx));
            });
        } else {
            cx.spawn_in(window, async move |weak, cx| {
                cx.background_executor().timer(next).await;
                let _ = weak.update_in(cx, |this, window, cx| this.step(window, cx));
            })
            .detach();
        }
    }

    fn step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.waiting = None;
        let (changed, in_sight) = self.motions.look(window);
        if changed {
            let _ = self.smoke.update(cx, |_, cx| cx.notify());
        }
        // Out of sight nothing asks again; what uncovers a slot draws the app,
        // and this layer with it.
        if in_sight && allowed(window, cx) {
            cx.notify();
        }
    }
}

impl Render for MotionLayer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let motions = self.motions.clone();
        let layer = cx.weak_entity();
        canvas(
            move |_, window, cx| {
                let now = cx.background_executor().now();
                let (slots, ms) = motions.drawn(now);
                if !allowed(window, cx) {
                    return Vec::new();
                }
                if let Some(next) = motions.next(ms) {
                    let _ = layer.update(cx, |this, cx| this.wait(next, window, cx));
                }
                let draw = |slot: Slot| {
                    let mut element = slot.moving.draw(ms, window, cx);
                    let room = slot.bounds.size.map(AvailableSpace::Definite);
                    window.with_content_mask(Some(slot.mask), |window| {
                        element.layout_as_root(room, window, cx);
                        element.prepaint_at(slot.bounds.origin, window, cx);
                    });
                    (slot.mask, element)
                };
                slots.into_iter().map(draw).collect::<Vec<_>>()
            },
            |_, drawn, window, cx| {
                for (mask, mut element) in drawn {
                    window.with_content_mask(Some(mask), |window| element.paint(window, cx));
                }
            },
        )
        .size_full()
    }
}

/// Takes over the system's Reduce Motion: at launch and with every phase of
/// the app, as Settings and Control Center lie over it.
pub(crate) fn follow_system(cx: &mut App) {
    #[cfg(target_os = "ios")]
    cx.set_reduce_motion(objc2_ui_kit::UIAccessibilityIsReduceMotionEnabled());
    #[cfg(not(target_os = "ios"))]
    let _ = cx;
}

/// The window's root: the app as it last drew itself, and what moves over it.
pub(crate) struct MotionRoot {
    smoke: Entity<Smoke>,
    layer: Entity<MotionLayer>,
    motions: Motions,
}

impl MotionRoot {
    pub(crate) fn new(smoke: Entity<Smoke>, cx: &mut App) -> Self {
        let motions = smoke.read(cx).motions.clone();
        motions.0.borrow_mut().layer = true;
        let layer = cx.new(|_| MotionLayer {
            motions: motions.clone(),
            smoke: smoke.downgrade(),
            waiting: None,
        });
        Self {
            smoke,
            layer,
            motions,
        }
    }
}

impl Render for MotionRoot {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Kept only while something moves: then, and only then, frames come
        // that the app did not ask for.
        let keep = allowed(window, cx) && !self.motions.0.borrow().slots.is_empty();
        let smoke = self.smoke.clone();
        let app = if keep {
            smoke
                .cached(StyleRefinement::default().size_full())
                .into_any_element()
        } else {
            smoke.into_any_element()
        };
        div().size_full().relative().child(app).child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .child(self.layer.clone()),
        )
    }
}
