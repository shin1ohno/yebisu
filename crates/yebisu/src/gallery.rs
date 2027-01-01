//! The gallery of the host: mods and layouts for Herdr's desktop app, chosen here
//! and run there (docs/remote-scene.md, "The gallery").
//!
//! This is a build of its own: the feature `gallery-list` compiles it in, and a
//! build for the App Store must not have it. scripts/ios/gallery_absent.py looks for
//! [`MARKER`] in the finished program. The app knows no entry and no address:
//! every row, text and picture comes from the host over the link of its window.
//!
//! The screen lies over the host's window and uses its link, because the host
//! takes one client at a time. `model` decides what is asked and what an answer
//! means; the rest draws it.
use crate::{
    question::{self, Asks, Gate},
    remote_scene::{Around, notice::said_by},
    shell::{
        scroll_indicator::ScrollIndicator,
        style::{metric, radius, shadow, text, tint, weight},
        text_size::TextPoints as _,
    },
};
use gpui::{
    AnyElement, App, AppContext as _, Bounds, Context, Entity, EventEmitter, FocusHandle,
    Focusable, KeyDownEvent, MouseButton, Pixels, RenderImage, Rgba, Role, ScrollStrategy,
    SharedString, Subscription, UniformListScrollHandle, Window, div, point, prelude::*, px, rgb,
    size,
};
use std::sync::Arc;
use yebisu_scene_client::{Error, Uplink};
use yebisu_scene_wire::{ClientControl, GalleryAnswer, HostControl};

mod card;
mod list;
mod look;
mod model;
mod page;
mod parts;
mod picture;
mod search;
mod shelf;
mod words;

use crate::settings_pages::sheet_layout::sheet_frame;
use look::Look;
use model::{Effect, Model};
use parts::Tone;
use picture::Part;
use search::{SearchField, Searched};
use shelf::Wanted;

/// Only this module has it, and every build with this module does.
pub(crate) const MARKER: &str = "yebisu-gallery-list-is-in-this-build";

const TITLE: &str = "Gallery";
const CLOSE: &str = "Close";
const BACK: &str = "‹ Gallery";
const STOP_ALL: &str = "Stop All";
const START_ALL: &str = "Start Again";
const HEADER_SIDE: f32 = 88.0;
const FOOTER: f32 = 68.0;
/// The list beside an entry, in a wide window.
const LIST: f32 = 340.0;

/// What the link of the host's window looks like from here.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Line {
    /// Why there is no connection, as a sentence of yebisu.
    pub(crate) trouble: Option<SharedString>,
    /// Trying again is for the person to decide.
    pub(crate) again: bool,
    /// The host's words about a window that has stopped.
    pub(crate) said: Option<String>,
}

/// What the gallery asks of the surface it lies on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum GalleryEvent {
    /// Back to the host's window.
    Hide,
    /// Dial again.
    Retry,
    Notice(String),
}

pub(crate) struct Gallery {
    /// yebisu's name of the host, never the host's own.
    host: SharedString,
    focus: FocusHandle,
    search: Entity<SearchField>,
    _searched: Subscription,
    model: Model,
    uplink: Option<Uplink>,
    line: Line,
    around: Around,
    /// It is on the screen, not kept behind the window.
    is_shown: bool,
    rows: UniformListScrollHandle,
    rows_thumb: ScrollIndicator,
    page_thumb: ScrollIndicator,
    card_thumb: ScrollIndicator,
    /// For the card.
    gate: Gate,
    /// A question of the host's window lies over the gallery.
    is_covered: bool,
    /// The picture of the entry on the screen, and the file it was made from.
    picture: Option<(String, Arc<RenderImage>)>,
}

impl EventEmitter<GalleryEvent> for Gallery {}

impl Focusable for Gallery {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// Where the sheet is in the window.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    bounds: Bounds<Pixels>,
    /// The list is beside the entry, not in its place.
    is_wide: bool,
    /// Room for the system's window controls at the ends of the header.
    leading: f32,
    trailing: f32,
}

fn place(window: &Window, around: &Around) -> Place {
    let safe = around.safe_area;
    let whole = window.viewport_size();
    let width = (f32::from(whole.width) - safe.left - safe.right).max(0.0);
    let foot = safe.bottom.max(around.keyboard);
    let height = (f32::from(whole.height) - safe.top - foot).max(0.0);
    let frame = sheet_frame(width, height);
    let bounds = Bounds::new(
        point(px(safe.left + frame.left), px(safe.top + frame.top)),
        size(px(frame.width), px(frame.height)),
    );
    // The controls lie in the band at the very top.
    let is_high = frame.top < crate::layout::SIDEBAR_HEADER_HEIGHT;
    let past = |reach: f32| if is_high { reach - frame.left } else { 0.0 };
    Place {
        bounds,
        is_wide: !frame.stacked,
        leading: past(around.leading).max(metric::INLINE_GAP),
        trailing: past(around.trailing).max(metric::INLINE_GAP),
    }
}

impl Gallery {
    pub(crate) fn new(host: SharedString, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(SearchField::new);
        let searched = cx.subscribe_in(&search, window, |this, _, Searched(words), _, cx| {
            let filter = this.model.shelf.wanted().filter;
            this.want(
                Wanted {
                    filter,
                    words: words.clone(),
                },
                cx,
            );
        });
        let rows = UniformListScrollHandle::new();
        let mut rows_thumb = ScrollIndicator::default();
        rows_thumb.share(&rows.0.borrow().base_handle);
        crate::diagnostics::record("gallery_opened");
        Self {
            host,
            focus: cx.focus_handle(),
            search,
            _searched: searched,
            model: Model::default(),
            uplink: None,
            line: Line::default(),
            around: Around::default(),
            is_shown: false,
            rows,
            rows_thumb,
            page_thumb: ScrollIndicator::default(),
            card_thumb: ScrollIndicator::default(),
            gate: Gate::default(),
            is_covered: false,
            picture: None,
        }
    }

    /// It comes on the screen and takes the keys. No keyboard comes with it.
    pub(crate) fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.is_shown = true;
        // What came of things done in the window meanwhile.
        self.model.shelf.changed();
        self.ask(cx);
        self.take_keys(window, cx);
    }

    /// The host's window has the screen again; what was looked at is kept.
    pub(crate) fn hide(&mut self) {
        self.is_shown = false;
        self.gate.start_over();
        self.gate.lose_press();
    }

    pub(crate) fn cover(&mut self, is_covered: bool, cx: &mut Context<Self>) {
        if self.is_covered != is_covered {
            self.is_covered = is_covered;
            self.gate.start_over();
            cx.notify();
        }
    }

    pub(crate) fn has_focus(&self, window: &Window, cx: &App) -> bool {
        self.focus.is_focused(window) || self.search.focus_handle(cx).is_focused(window)
    }

    /// Whether a card waits for an answer.
    pub(crate) const fn asks(&self) -> bool {
        self.model.card.is_some()
    }

    /// The card of the model comes up once no finger is down.
    fn show_card(&mut self, cx: &mut Context<Self>) {
        if self.model.card.is_some() && !self.gate.is_open() && self.gate.open() {
            cx.notify();
        }
    }

    pub(crate) fn take_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub(crate) fn set_around(&mut self, around: Around, cx: &mut Context<Self>) {
        if self.around != around {
            self.around = around;
            cx.notify();
        }
    }

    /// The connection that takes questions now, and what the person has to know
    /// about it.
    pub(crate) fn follow(&mut self, uplink: Option<Uplink>, line: Line, cx: &mut Context<Self>) {
        let connection = uplink.as_ref().map(Uplink::connection);
        // The host's window has news far more often than its link.
        if self.line == line && self.uplink.as_ref().map(Uplink::connection) == connection {
            return;
        }
        self.uplink = uplink;
        self.line = line;
        let effects = self.model.connect(connection);
        self.act(effects, cx);
        cx.notify();
    }

    /// Something the host said. False if it was not for the gallery.
    pub(crate) fn hear(&mut self, control: &HostControl, cx: &mut Context<Self>) -> bool {
        let (was_mine, effects) = match control {
            HostControl::Gallery { id, answer } => (true, self.model.hear(*id, answer.clone())),
            HostControl::Content {
                id,
                offset,
                total,
                data,
                error,
            } => {
                let part = Part {
                    offset: *offset,
                    total: *total,
                    data: data.clone(),
                    error: error.clone(),
                };
                let (was_mine, effect) = self.model.hear_part(*id, &part);
                (was_mine, effect.into_iter().collect())
            }
            _ => (false, Vec::new()),
        };
        if was_mine {
            self.act(effects, cx);
            cx.notify();
        }
        was_mine
    }

    fn act(&mut self, effects: Vec<Effect>, cx: &mut Context<Self>) {
        for effect in effects {
            match effect {
                Effect::Top => self.rows.scroll_to_item_strict(0, ScrollStrategy::Top),
                Effect::Shown => cx.emit(GalleryEvent::Hide),
                Effect::Say(words) => {
                    cx.emit(GalleryEvent::Notice(said_by(&self.host, &words)));
                }
                Effect::Asks => {
                    // Another card than the one before.
                    self.gate.close();
                    self.show_card(cx);
                    self.card_thumb = ScrollIndicator::default();
                    if !self.is_shown {
                        let words = "The gallery waits for your approval.";
                        cx.emit(GalleryEvent::Notice(words.to_owned()));
                    }
                }
                Effect::Unpack { path, bytes } => self.unpack(path, bytes, cx),
            }
        }
        self.ask(cx);
    }

    /// Unpacks a picture away from the UI thread.
    fn unpack(&self, path: String, bytes: Vec<u8>, cx: &mut Context<Self>) {
        let work = cx
            .background_executor()
            .spawn(async move { picture::unpack(&bytes) });
        cx.spawn(async move |weak, cx| {
            let pixels = work.await;
            let _closed = weak.update(cx, |this, cx| {
                match pixels {
                    Some(pixels) => this.picture = Some((path, picture::texture(pixels))),
                    None => this.model.picture_broke(&path),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Sends what has to be asked. Never blocks; a message that a connection did
    /// not take is lost with it.
    fn ask(&mut self, cx: &mut Context<Self>) {
        loop {
            let Some(uplink) = &self.uplink else {
                return;
            };
            let mut refused = Vec::new();
            for control in self.model.questions() {
                let id = match &control {
                    ClientControl::Gallery { id, .. } | ClientControl::Fetch { id, .. } => *id,
                    _ => continue,
                };
                match uplink.send(control) {
                    Ok(()) | Err(Error::Offline | Error::Full(_)) => {}
                    Err(error) => {
                        tracing::warn!(%error, "gallery question refused");
                        refused.push(id);
                    }
                }
            }
            if refused.is_empty() {
                return;
            }
            // Nobody will answer them.
            for id in refused {
                let text = "yebisu cannot ask the host for this.".to_owned();
                self.model.hear(id, GalleryAnswer::Failed { text });
            }
            cx.notify();
        }
    }

    fn want(&mut self, wanted: Wanted, cx: &mut Context<Self>) {
        if self.model.shelf.want(wanted) {
            self.ask(cx);
            cx.notify();
        }
    }

    /// Something the person did.
    fn change(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Model),
    ) {
        // The keyboard goes with the search field's focus.
        self.focus.focus(window, cx);
        let had_card = self.model.card.is_some();
        change(&mut self.model);
        if !had_card || self.model.card.is_none() {
            self.gate.close();
            self.show_card(cx);
        }
        self.ask(cx);
        cx.notify();
    }

    /// Escape goes back one step.
    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_covered {
            // For the question above.
            return;
        }
        let search = self.search.read(cx);
        let is_typing = search.focus_handle(cx).is_focused(window);
        if is_typing && search.is_composing() {
            return;
        }
        let key = event.keystroke.key.as_str();
        let platform = event.keystroke.modifiers.platform;
        match (platform, key) {
            _ if event.is_held && !is_typing => {}
            _ if self.model.card.is_some() => {
                if self.gate.is_refused_by(event, cx) {
                    self.change(window, cx, |model| model.answer_card(false));
                }
            }
            (true, "f") => {
                self.search.focus_handle(cx).focus(window, cx);
                window.request_virtual_keyboard();
                cx.notify();
            }
            (false, "escape") if self.model.entry.is_some() => {
                self.change(window, cx, Model::leave_entry);
            }
            (false, "escape") => cx.emit(GalleryEvent::Hide),
            // The system types it into the field.
            _ if is_typing => return,
            _ => {}
        }
        cx.stop_propagation();
        window.prevent_default();
    }

    /// Lets go of a picture that is not on the screen any more.
    fn let_go(&mut self, window: &mut Window) {
        let entry = self.model.entry.as_ref();
        let wanted = entry.map(|entry| entry.picture.path());
        let old = self
            .picture
            .take_if(|(path, _)| Some(path.as_str()) != wanted);
        if let Some((_, image)) = old {
            let _gone = window.drop_image(image);
        }
    }

    /// The surface closes.
    pub(crate) fn close(&mut self, window: &mut Window) {
        self.model.leave_entry();
        self.let_go(window);
    }

    /// For the Simulator's checks. It names no entry.
    pub(crate) fn report(&self) -> serde_json::Value {
        let shelf = &self.model.shelf;
        serde_json::json!({
            "shown": self.is_shown,
            "online": self.model.is_online(),
            "filter": shelf.wanted().filter.label(),
            "rows": shelf.rows(),
            "failed": shelf.failed().is_some(),
            "stopped": shelf.stopped,
            "entry": self.model.entry.is_some(),
            "picture": self.picture.is_some(),
            "works": self.model.work.is_some(),
            "card": self.model.card.is_some(),
        })
    }

    fn render_header(&self, place: &Place, look: &Look, cx: &mut Context<Self>) -> AnyElement {
        let is_back = !place.is_wide && self.model.entry.is_some();
        let side = || div().w(px(HEADER_SIDE)).flex_none();
        let back = is_back.then(|| {
            parts::plain_button("gallery-back", BACK, look)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.change(window, cx, Model::leave_entry);
                }))
                .children(crate::qa_ax::mark(
                    crate::qa_ax::ids::GALLERY_BACK,
                    "Back to the gallery",
                ))
        });
        let close = parts::plain_button("gallery-close", CLOSE, look)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(GalleryEvent::Hide)))
            .children(crate::qa_ax::mark(crate::qa_ax::ids::GALLERY_CLOSE, CLOSE));
        div()
            .id("gallery-header")
            .debug_selector(|| "gallery-header".into())
            .h(px(metric::SHEET_HEADER))
            .flex_none()
            .flex()
            .items_center()
            .pl(px(place.leading))
            .pr(px(place.trailing))
            .border_b_1()
            .border_color(rgb(look.line))
            .child(side().children(back))
            .child(
                div()
                    .id("gallery-title")
                    .role(Role::Heading)
                    .flex_1()
                    .min_w_0()
                    .text_center()
                    .truncate()
                    .text_points(text::SHEET_TITLE)
                    .font_weight(weight::SEMIBOLD)
                    .child(format!("{TITLE} on {}", self.host)),
            )
            .child(side().flex().justify_end().child(close))
            .into_any_element()
    }

    /// What the host does now, and the switch that ends all of it.
    fn render_footer(&self, look: &Look, cx: &mut Context<Self>) -> AnyElement {
        let model = &self.model;
        let is_stopped = model.shelf.stopped;
        let host = &self.host;
        let (words, ink) = match (model.switching(), &model.switch_failed, &model.work) {
            (Some(true), ..) => (
                format!("Asked {host} to stop everything of the gallery…"),
                look.yellow,
            ),
            (Some(false), ..) => (format!("Asked {host} to start it again…"), look.muted),
            (None, Some(why), _) => (why.clone(), look.red),
            (None, None, Some(work)) => (format!("{}: {}…", work.name, work.words), look.muted),
            _ if !model.is_online() => (format!("Not connected to {host}."), look.yellow),
            _ if is_stopped => (
                format!("Stopped. Nothing of the gallery runs on {host}."),
                look.yellow,
            ),
            _ => (
                format!("What you install here runs on {host}, not on this iPad."),
                look.muted,
            ),
        };
        let (label, stop) = if is_stopped {
            (START_ALL, false)
        } else {
            (STOP_ALL, true)
        };
        let is_free = if stop {
            model.is_online() && model.switching() != Some(true)
        } else {
            model.is_free()
        };
        let tone = if stop { Tone::Danger } else { Tone::Usual };
        let switch = parts::button("gallery-switch", label, tone, is_free, look)
            .when(is_free, |button| {
                button.on_click(cx.listener(move |this, _, window, cx| {
                    this.change(window, cx, |model| model.switch(stop));
                }))
            })
            .children(crate::qa_ax::mark(crate::qa_ax::ids::GALLERY_SWITCH, label));
        div()
            .id("gallery-footer")
            .debug_selector(|| "gallery-footer".into())
            .min_h(px(FOOTER))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(metric::GAP))
            .px(px(metric::SIDE))
            .py(px(metric::SMALL_INSET))
            .border_t_1()
            .border_color(rgb(look.line))
            .child(
                div()
                    .id("gallery-state")
                    .debug_selector(|| "gallery-state".into())
                    .role(Role::Status)
                    .flex_1()
                    .min_w_0()
                    .line_clamp(3)
                    .text_points(text::SECONDARY)
                    .text_color(rgb(ink))
                    .child(words),
            )
            .child(switch)
            .into_any_element()
    }
}

impl Render for Gallery {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.let_go(window);
        let look = Look::of(window);
        let place = place(window, &self.around);
        let has_entry = self.model.entry.is_some();
        let list = (place.is_wide || !has_entry).then(|| {
            let list = div().h_full().min_h_0().flex().flex_col();
            let list = if place.is_wide {
                list.w(px(LIST))
                    .flex_none()
                    .border_r_1()
                    .border_color(rgb(look.line))
            } else {
                list.w_full()
            };
            list.child(self.render_list(&look, cx))
        });
        let page = (place.is_wide || has_entry).then(|| self.render_page(&place, &look, cx));
        let panel = div()
            .id("gallery-panel")
            .debug_selector(|| "gallery-panel".into())
            .role(Role::Dialog)
            .aria_label(format!("{TITLE} on {}", self.host))
            .absolute()
            .left(place.bounds.origin.x)
            .top(place.bounds.origin.y)
            .w(place.bounds.size.width)
            .h(place.bounds.size.height)
            .flex()
            .flex_col()
            .bg(rgb(look.surface))
            .text_color(rgb(look.text))
            .text_points(text::BASE)
            .border_1()
            .border_color(rgb(look.line))
            .rounded(px(radius::SHEET))
            .shadow(vec![shadow::SHEET.box_shadow()])
            .overflow_hidden()
            .occlude()
            .child(self.render_header(&place, &look, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .children(list)
                    .children(page),
            )
            .child(self.render_footer(&look, cx));
        div()
            .id(MARKER)
            .debug_selector(|| "gallery".into())
            .absolute()
            .inset_0()
            .occlude()
            .bg::<Rgba>(tint::SHEET_SCRIM.into())
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_key_up(|_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .child(question::ear(&cx.entity()))
            .child(panel)
            .children(self.render_card(&place, &look, window, cx))
    }
}

impl Asks for Gallery {
    fn gate(&mut self) -> &mut Gate {
        &mut self.gate
    }

    fn is_on_top(&self, window: &Window, cx: &Context<Self>) -> bool {
        let is_bare = !self.is_covered && !self.around.is_noted;
        self.is_shown && is_bare && self.has_focus(window, cx)
    }

    fn fingers_up(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.show_card(cx);
    }
}

#[cfg(test)]
mod tests;
