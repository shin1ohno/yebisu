//! #238 E-1 spike: the adopted mod scene in M2, the right dock, at the
//! rectangle L0 computed for it, or over the terminal where M2 has no room.
//! Owner: the E-1 stream.
//!
//! Decoding and adoption run on a background task; the UI thread installs
//! the latest scene and draws it. Taps and keys go to `ModViewState::hit`,
//! which queues the runner's events. Which mod is drawn is in
//! `mod_panels.rs`.
use super::{
    disconnect::DisconnectFade,
    style::{color, metric, text},
    tab_row::icons::Icon,
};
use crate::shell::text_size::TextPoints as _;
use crate::{
    app::Smoke,
    layout::{Rect, Region},
    mod_view::{self, Fixture, Session, load_guard::LoadGuard, wire},
};
use gpui::{AnyElement, Context, HitboxBehavior, Role, Window, canvas, div, prelude::*, px, rgb};
use std::{collections::BTreeSet, path::PathBuf, rc::Rc};

/// QA: the fixture publication a running app draws in M2 (`counter`,
/// `status`, `form`, `nested`, `list`, `text`). There is no line to a runner yet.
pub(crate) const FIXTURE_ENV: &str = "YEBISU_MOD_FIXTURE";

/// The mod the fixtures come from.
const FIXTURE_MOD: &str = "fixture";

/// The loading markers of the mods (`mod_view/load_guard.rs`).
#[derive(Debug, Default)]
pub(crate) struct Loading {
    /// Where the markers are; without it nothing is marked.
    pub(super) root: Option<PathBuf>,
    /// The mods this launch has drawn: only a mod's first load is marked.
    proven: BTreeSet<String>,
    /// Adopted, and not drawn yet.
    pub(super) waiting: Vec<(String, LoadGuard)>,
    /// The fixture last asked for, for another try.
    fixture: Option<String>,
}

impl Smoke {
    /// Reads the QA fixture request once per process.
    pub(crate) fn mod_view_tick(&mut self, cx: &mut Context<Self>) {
        if self.shell.mod_view.requested {
            return;
        }
        self.shell.mod_view.requested = true;
        if let Ok(name) = std::env::var(FIXTURE_ENV) {
            self.shell.mod_panels.loading.root = sheprd_client::local_path::state_dir();
            self.load_mod_fixture(name, cx);
        }
    }

    /// Adopts fixture `name` off the UI thread, then installs it.
    pub(crate) fn load_mod_fixture(&mut self, name: String, cx: &mut Context<Self>) {
        self.shell.mod_panels.loading.fixture = Some(name.clone());
        let publish = move || Fixture::from_name(&name)?.publish(1);
        self.load_mod(FIXTURE_MOD.into(), publish, false, cx);
    }

    /// Tries a mod again that was skipped because it ended a launch.
    pub(crate) fn retry_mod(&mut self, id: &str, cx: &mut Context<Self>) {
        let loading = &self.shell.mod_panels.loading;
        if let Some(name) = loading.fixture.clone().filter(|_| id == FIXTURE_MOD) {
            let publish = move || Fixture::from_name(&name)?.publish(1);
            self.load_mod(FIXTURE_MOD.into(), publish, true, cx);
        }
    }

    /// Adopts what mod `id` publishes off the UI thread, then installs it.
    /// The first load of a launch is marked on the disk until it was drawn,
    /// so a mod that ends yebisu does so once, not at every launch.
    pub(crate) fn load_mod(
        &mut self,
        id: String,
        publish: impl FnOnce() -> mod_view::Result<wire::Publish> + Send + 'static,
        asked: bool,
        cx: &mut Context<Self>,
    ) {
        let loading = &self.shell.mod_panels.loading;
        let root = loading.root.clone();
        let guard = root
            .filter(|_| !loading.proven.contains(&id))
            .map(|root| LoadGuard::new(root, &id));
        let (name, marked) = (id.clone(), guard.clone());
        let adopted = cx.background_spawn(async move {
            let publish = publish()?;
            if let Some(guard) = &marked {
                guard.begin(&publish, asked)?;
            }
            let scene = Session::named(&name)?.adopt(publish);
            if let (Err(_), Some(guard)) = (&scene, &marked) {
                guard.end();
            }
            scene
        });
        cx.spawn(async move |weak, cx| {
            let result = adopted.await;
            // The view may be gone; nothing to draw then.
            weak.update(cx, |this, cx| {
                if let (Ok(_), Some(guard)) = (&result, guard) {
                    let waiting = &mut this.shell.mod_panels.loading.waiting;
                    waiting.retain(|(other, _)| *other != id);
                    waiting.push((id.clone(), guard));
                }
                this.install_mod(&id, result);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// An element whose paint ends the markers of the mods painted before it,
    /// while there are any.
    pub(super) fn mod_load_mark(&self, cx: &Context<Self>) -> Option<AnyElement> {
        if self.shell.mod_panels.loading.waiting.is_empty() {
            return None;
        }
        let weak = cx.entity().downgrade();
        let mark = canvas(
            |_, _, _| {},
            move |_, _, _, cx| {
                // Run when the whole frame is drawn.
                cx.defer(move |cx| {
                    weak.update(cx, |this, cx| this.mod_drawn(cx)).ok();
                });
            },
        );
        Some(mark.absolute().size_0().into_any_element())
    }

    /// What the frame shows of the mods did no harm, so their markers go.
    pub(super) fn mod_drawn(&mut self, cx: &mut Context<Self>) {
        let loading = &mut self.shell.mod_panels.loading;
        for (id, guard) in loading.waiting.drain(..) {
            loading.proven.insert(id);
            cx.background_spawn(async move { guard.end() }).detach();
        }
    }

    /// The latest scene replaces the previous one of its mod; a refusal
    /// keeps it under one line that says why.
    pub(crate) fn install_mod_scene(&mut self, result: mod_view::Result<mod_view::Scene>) {
        let id = result.as_ref().ok().and_then(|scene| scene.source.copy());
        let id = id.unwrap_or_default().to_owned();
        self.install_mod(&id, result);
    }

    /// The scene or its notice at `rect` (L0's M2), or `None` without a region
    /// or before a first publication.
    pub(crate) fn render_mod_dock(
        &mut self,
        rect: Option<Rect>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let rect = rect?;
        if self.shell.mod_view.scene.is_none() && self.shell.mod_view.error.is_none() {
            return None;
        }
        self.shell.mod_panels.drawn = true;
        let faded = self.shell.fit.disconnect.fade(self.fit_now()) != DisconnectFade::Visible;
        self.shell.mod_view.faded = faded;
        self.shell.mod_view.copy_on_select = self.handoff.copy_on_select;
        let focus = self.shell.mod_view.focus_handle(cx);
        let owner = cx.entity().downgrade();
        let route: mod_view::Route = Rc::new(move |hit, _, cx| {
            owner
                .update(cx, |this, cx| {
                    if let mod_view::Hit::Link(url) = &hit {
                        this.open_mod_link(url, cx);
                        cx.notify();
                        return;
                    }
                    if matches!(hit, mod_view::Hit::Tap(_) | mod_view::Hit::Key(_)) {
                        let origin = this.viewed_origin();
                        this.shell.mod_view.seen_from(origin);
                    }
                    if mod_view::deliver(&mut this.shell.mod_view, hit, cx) {
                        cx.notify();
                    }
                })
                .ok();
        });
        let front_layers = self.front_layers.clone();
        let mark = self.mod_load_mark(cx);
        Some(
            div()
                .id("shell-mod-dock")
                .debug_selector(|| "shell-mod-dock".into())
                .absolute()
                .left(px(rect.x))
                .top(px(rect.y))
                .w(px(rect.width))
                .h(px(rect.height))
                // A press, a touch or a scroll here is the mod's alone.
                .child(
                    canvas(
                        move |bounds, window, _| {
                            front_layers.push(window.insert_hitbox(bounds, HitboxBehavior::Normal));
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .size_full(),
                )
                .child(mod_view::slot(&self.shell.mod_view, &focus, route))
                // Painted after the scene: it is safe once this ran.
                .children(mark)
                .into_any_element(),
        )
    }

    /// The region over the terminal, as wide as the window, under a bar with
    /// its name and Close. It goes by itself once M2 fits.
    pub(super) fn render_mod_cover(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.shell.mod_panels.over {
            return None;
        }
        if !self.terminal.open || !self.withdrawn_mod_regions(window).contains(&Region::M2) {
            self.shell.mod_panels.over = false;
            return None;
        }
        let viewport = window.viewport_size();
        let insets = self.platform_insets(window);
        let safe = insets.safe_area;
        let bar = metric::TOUCH;
        let (left, top) = (f32::from(safe.left).max(0.), f32::from(safe.top).max(0.));
        let bottom = f32::from(safe.bottom.max(insets.ime.bottom)).max(0.);
        let width = (f32::from(viewport.width) - left - f32::from(safe.right).max(0.)).max(0.);
        let height = (f32::from(viewport.height) - top - bottom).max(0.);
        let region = Rect::new(0., bar, width, (height - bar).max(0.));
        let region = self.render_mod_dock(Some(region), cx)?;
        let entries = self.mod_entries();
        let shown = entries.iter().find(|e| e.id == self.shell.mod_view.id);
        let name = shown.map(|entry| entry.label.clone()).unwrap_or_default();
        let controls = self.platform_window_controls(window).clearance();
        let leading = if controls.rail_top > 0. {
            controls.header_leading
        } else {
            metric::INSET
        };
        let close = div()
            .id("shell-mod-cover-close")
            .debug_selector(|| "shell-mod-cover-close".into())
            .role(Role::Button)
            .aria_label(format!("Close {name}"))
            .flex_none()
            .h_full()
            .px(px(metric::INSET))
            .flex()
            .items_center()
            .text_color(rgb(color::MUTED))
            .child("Close")
            .on_click(cx.listener(|this, _, _, cx| {
                this.uncover_terminal(cx);
                cx.stop_propagation();
            }));
        Some(
            div()
                .id("shell-mod-cover")
                .debug_selector(|| "shell-mod-cover".into())
                .absolute()
                .inset_0()
                .occlude()
                .bg(rgb(color::BACKGROUND))
                .text_color(rgb(color::TEXT))
                .child(
                    div()
                        .absolute()
                        .left(px(left))
                        .top(px(top))
                        .w(px(width))
                        .h(px(height))
                        .child(
                            div()
                                .h(px(bar))
                                .w_full()
                                .pl(px(leading))
                                .pr(px(controls.tab_row_trailing.max(0.)))
                                .flex()
                                .items_center()
                                .gap(px(metric::INLINE_GAP))
                                .bg(rgb(color::SURFACE))
                                .child(Icon::Mods.muted())
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_points(text::NAME)
                                        .child(name),
                                )
                                .child(close),
                        )
                        .child(region),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
#[path = "mod_dock_tests.rs"]
mod tests;
