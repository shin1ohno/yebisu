//! A window of the host on the whole of yebisu's window: docs/remote-scene.md.
//!
//! The host runs Herdr's desktop app and sends paint operations; this view
//! paints them (`paint`), says what fingers, keys and input methods do
//! (`pointer`, `keys`, `ime`) and draws what is yebisu's own around the picture:
//! a bar with the way back, a row of keys, and notes about the link (`chrome`,
//! `notice`). The link, its queues and every rule that needs no GPUI are in
//! `yebisu-scene-client`.
//!
//! The view exists only while a remote window is open. It hears of news through
//! a doorbell, so nothing polls, and everything that blocks is on the link's own
//! threads. All that comes from the host is untrusted.
use gpui::{
    App, AppContext as _, Bounds, Context, CursorStyle, EventEmitter, FocusHandle, Focusable,
    HitboxBehavior, IntoElement, ParentElement as _, Pixels, Render, SharedString, Styled as _,
    Subscription, Task, Window, canvas, div, fill, prelude::*, rgb,
};
use std::time::{Duration, Instant};
use yebisu_scene_client::{
    Client, Doorbell, Fault, Fit, Halves, Insets, Keys, Link, Placement, Screen, Settled, Status,
    Surroundings, Timing,
};
use yebisu_scene_wire::{ClientControl, Viewport};

mod address;
mod chrome;
pub(crate) mod command;
#[cfg(any(target_os = "ios", test))]
pub(crate) mod dial;
pub(crate) mod files;
#[cfg(feature = "gallery-list")]
mod gallery;
mod gradient;
mod ime;
mod keys;
mod kitchen;
pub(crate) mod letters;
mod make;
#[cfg(target_os = "ios")]
mod native;
#[cfg(not(feature = "gallery-list"))]
mod no_gallery;
mod noise;
pub(crate) mod notice;
mod paint;
mod pointer;
#[cfg(any(test, all(target_os = "ios", target_abi = "sim")))]
pub(crate) mod replay;
mod share;
pub(crate) mod sheet;
mod spend;
mod textures;
mod viewer;
mod voice;

use crate::{
    notifications::sound::Source,
    question::{self, Gate},
    shell::style::{color, tint},
};

/// How long a size must stay the same before the host is asked for it.
const CALM: Duration = Duration::from_millis(150);

/// A software keyboard that is away for this long was put away.
const KEYBOARD_GONE: Duration = Duration::from_millis(500);

/// The language yebisu speaks; the host's windows speak it too.
const LOCALE: &str = "en-US";

/// Dials the host. Runs on the link's thread, so it may block.
pub(crate) type Dial = Box<dyn FnMut() -> Result<Halves, Fault> + Send>;

/// What the app's window leaves to the surface; the app measures it for every
/// frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Around {
    pub(crate) safe_area: Insets,
    /// The height of a keyboard docked along the bottom; 0 for a floating one.
    pub(crate) keyboard: f32,
    /// What the window's own controls take at the two ends of the bar.
    pub(crate) leading: f32,
    pub(crate) trailing: f32,
    /// A software keyboard is on the screen, docked or not.
    pub(crate) software_keyboard: bool,
    pub(crate) hardware_keyboard: bool,
    /// A note of the app lies over the surface. No question can be read then.
    pub(crate) is_noted: bool,
}

impl Around {
    /// The height below the picture in a window this wide: the key row, and what
    /// it stands on. A hardware keyboard has the keys, so there is no row.
    pub(crate) fn foot(&self, width: f32) -> f32 {
        let row = if self.hardware_keyboard {
            0.0
        } else {
            chrome::row_height(width - self.safe_area.left - self.safe_area.right)
        };
        self.safe_area.bottom.max(self.keyboard) + row
    }
}

/// What the surface asks of the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SurfaceEvent {
    /// The person wants to go back.
    Close,
    /// A sentence of yebisu for the note, as plain text.
    Notice(String),
    /// A notification of the host, and its tag.
    Notify {
        words: String,
        tag: String,
    },
    NotifyEnd(String),
    Sound(Source),
    SoundEnd,
    /// What the app's icon shows; 0 is nothing.
    Badge(u32),
}

pub(crate) struct RemoteSurface {
    focus: FocusHandle,
    /// The host's name for the person.
    host: SharedString,
    timing: Timing,
    /// Taken by the first frame that has room for a picture.
    dial: Option<Dial>,
    link: Option<Link>,
    listening: Option<Task<()>>,
    /// The link's threads could not be started.
    broken: bool,
    /// The app is off the screen: do not dial.
    paused: bool,
    /// Nobody looks, though the connection stands.
    hidden: bool,
    /// What the host was told about that last, and over which connection.
    sight: (u64, bool),

    around: Around,
    fit: Option<Fit>,
    /// The size of a recording that is played back, instead of the window's.
    fixed: Option<Viewport>,
    focus_events: Vec<Subscription>,
    size: Settled<Viewport>,
    size_timer: Option<Task<()>>,

    status: Status,
    screen: Screen,
    /// The newest picture that has come, by epoch and number; it may still be in
    /// the kitchen.
    newest: Option<(u32, u32)>,
    kitchen: kitchen::Kitchen,
    cursor: CursorStyle,
    store: textures::Store,
    /// Operations of the last picture that could not be painted.
    omitted: usize,
    /// How often the pictures were painted.
    paints: u64,

    keys: Keys,
    /// Hardware keys the host believes to be down.
    down: Vec<String>,
    repeat: Option<Task<()>>,
    /// What the keyboard was last asked for.
    keyboard_wanted: bool,
    /// Runs while the keyboard is away without a known reason.
    keyboard_gone: Option<Task<()>>,
    pointer: pointer::Pointer,
    ime: ime::Composition,
    notice: notice::Notice,
    /// For the questions in `notice`.
    gate: Gate,
    files: Option<files::Open>,
    viewer: viewer::Shelf,
    noise: noise::Noise,
    /// As if somebody heard what is made for VoiceOver.
    #[cfg(test)]
    test_listens: bool,
    /// Folders of this host where the person chose something before.
    pub(crate) places: files::Places,
    #[cfg(feature = "gallery-list")]
    gallery: gallery::Slot,
}

impl EventEmitter<SurfaceEvent> for RemoteSurface {}

impl Focusable for RemoteSurface {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl RemoteSurface {
    pub(crate) fn new(
        host: impl Into<SharedString>,
        dial: Dial,
        timing: Timing,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            focus: cx.focus_handle(),
            host: host.into(),
            timing,
            dial: Some(dial),
            link: None,
            listening: None,
            broken: false,
            paused: false,
            hidden: false,
            sight: (0, true),
            around: Around::default(),
            fit: None,
            fixed: None,
            focus_events: Vec::new(),
            size: Settled::new(CALM),
            size_timer: None,
            status: Status::default(),
            screen: Screen::default(),
            newest: None,
            kitchen: kitchen::Kitchen::default(),
            cursor: CursorStyle::default(),
            store: textures::Store::default(),
            omitted: 0,
            paints: 0,
            keys: Keys::default(),
            down: Vec::new(),
            repeat: None,
            keyboard_wanted: false,
            keyboard_gone: None,
            pointer: pointer::Pointer::default(),
            ime: ime::Composition::default(),
            notice: notice::Notice::default(),
            gate: Gate::default(),
            files: None,
            viewer: viewer::Shelf::default(),
            noise: noise::Noise::default(),
            #[cfg(test)]
            test_listens: false,
            places: files::Places::default(),
            #[cfg(feature = "gallery-list")]
            gallery: gallery::Slot::default(),
        }
    }

    /// What surrounds the surface now. True when it changed, and the surface
    /// has to be drawn again.
    pub(crate) fn set_around(
        &mut self,
        around: Around,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.around == around {
            return false;
        }
        let gone = self.around.software_keyboard && !around.software_keyboard;
        self.around = around;
        if around.software_keyboard {
            self.keyboard_gone = None;
        } else if gone && self.misses_keyboard(window) {
            // It also goes for a moment when it is split or begins to float.
            self.keyboard_gone = Some(cx.spawn_in(window, async move |weak, cx| {
                cx.background_executor().timer(KEYBOARD_GONE).await;
                let _closed = weak.update_in(cx, |this, window, cx| {
                    if this.misses_keyboard(window) {
                        this.keys.keyboard_dismissed();
                        this.keyboard_wanted = this.takes_text();
                        cx.notify();
                    }
                });
            }));
        }
        true
    }

    /// The software keyboard is away although nothing here wants that: then the
    /// person put it away with its own key. Where the app or the system took it,
    /// the surface has lost the focus, the window or the field.
    fn misses_keyboard(&self, window: &Window) -> bool {
        !self.around.software_keyboard
            && !self.around.hardware_keyboard
            && window.is_window_active()
            && self.focus.is_focused(window)
            && self.keyboard_wanted
    }

    /// Puts the picture where there is room, and tells the host its size once it
    /// has settled. The first call that finds room dials.
    fn arrange(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let size = window.viewport_size();
        let (width, height) = (f32::from(size.width), f32::from(size.height));
        let surroundings = Surroundings {
            width,
            height,
            scale: window.scale_factor(),
            safe_area: self.around.safe_area,
            bar: chrome::BAR,
            keyboard: self.around.foot(width),
        };
        // Without room it keeps the size it had.
        let Some(mut fit) = surroundings.fit().or(self.fit) else {
            return;
        };
        if let Some(fixed) = self.fixed {
            fit.viewport = fixed;
        }
        self.fit = Some(fit);
        let now = cx.background_executor().now();
        let settled = self.size.offer(fit.viewport, now);
        match (&self.link, settled) {
            (None, _) => self.start(fit.viewport, window, cx),
            (Some(link), Some(viewport)) => {
                if let Err(error) = link.resize(viewport) {
                    tracing::warn!(%error, "remote window size refused");
                }
            }
            (Some(_), None) => {}
        }
        self.size_timer = self.size.due().map(|due| {
            let wait = due.saturating_duration_since(now);
            cx.spawn(async move |weak, cx| {
                cx.background_executor().timer(wait).await;
                let _closed = weak.update(cx, |_, cx| cx.notify());
            })
        });
    }

    fn start(&mut self, viewport: Viewport, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dial) = self.dial.take() else {
            return;
        };
        // A sheet over the surface has the keys: a finger or key that was down
        // will not be heard to go up.
        let gone = cx.on_blur(&self.focus, window, |this, _, cx| this.let_go(cx));
        self.focus_events = vec![gone];
        let client = Client {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            locale: LOCALE.to_owned(),
            viewport,
            dark: is_dark(window),
            reduce_motion: cx.reduce_motion(),
        };
        match Link::start(client, dial, self.timing) {
            Ok(link) => {
                if self.paused {
                    link.pause();
                }
                self.listening = Some(listen(link.doorbell(), window, cx));
                self.link = Some(link);
            }
            Err(error) => {
                tracing::error!(%error, "remote window link did not start");
                self.broken = true;
            }
        }
    }

    /// Takes everything new off the link.
    fn read_news(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(link) = &self.link else {
            return;
        };
        let mut news = link.take();
        let is_next = news.connection != self.screen.connection();
        if news.status.is_connected() && (is_next || !self.status.is_connected()) {
            // The host answers again; what it said at its last end is over. Nobody
            // may have seen that end.
            self.notice.said = None;
        }
        self.status = news.status;
        self.cursor = pointer::cursor(news.cursor.as_deref());
        let pictures = std::mem::take(&mut news.frames);
        let newest = pictures
            .iter()
            .map(|shown| (shown.epoch(), shown.frame().id));
        self.newest = self.newest.max(newest.max());
        let events = self.screen.update(news);
        self.serve(pictures, window, cx);
        self.tell_sight();
        self.forget_words();
        for event in &events {
            self.hear_again(event, cx);
        }
        for event in events {
            self.hear(event, window, cx);
        }
        self.look(window, cx);
    }

    /// The host goes on after its words: a picture is shown that came later.
    fn forget_words(&mut self) {
        let layers = self.screen.layers().iter();
        let shown = layers.map(|shown| (shown.epoch(), shown.frame().id)).max();
        if self.screen.is_live() && shown > self.notice.said_over {
            self.notice.said = None;
        }
    }

    /// Everything that depends on which pictures are on the screen.
    fn look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.forget_words();
        self.ask_next(window, cx);
        self.follow_front(window, cx);
        self.gallery_follows(cx);
        self.redraw_files(cx);
        self.follow_viewer(cx);
        self.follow_badge(cx);
        cx.notify();
    }

    /// Keys, the composition and the keyboard belong to the window in front.
    fn follow_front(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let front = self.screen.front().map(|shown| shown.key_window());
        let said = self.keys.set_window(front);
        self.say(said);
        self.watch_repeat(cx);
        if self.ime.follow(front) {
            window.notify_text_input_changed(&self.focus);
        }
        self.follow_keyboard(window);
    }

    /// The window's keys are the surface's now.
    pub(crate) fn take_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_taken = self.viewer_takes_keys(window, cx)
            || self.files_take_keys(window, cx)
            || self.gallery_takes_keys(window, cx);
        if is_taken {
            return;
        }
        self.focus.focus(window, cx);
        // Whatever had them took the keyboard away.
        self.keyboard_wanted = false;
        self.follow_keyboard(window);
        cx.notify();
    }

    /// Whether typed text goes to the host now.
    fn takes_text(&self) -> bool {
        self.keys.wants_keyboard() && !self.gate.is_open() && !self.sheet_is_shown()
    }

    /// A sheet over the picture has the keys.
    fn sheet_is_shown(&self) -> bool {
        self.files_are_shown() || self.gallery_is_shown()
    }

    /// Asks for the software keyboard when it is wanted anew. It goes by itself
    /// when `accepts_text_input` says no.
    fn follow_keyboard(&mut self, window: &Window) {
        let wanted = self.takes_text();
        if wanted && !self.keyboard_wanted && self.focus.is_focused(window) {
            window.request_virtual_keyboard();
        }
        self.keyboard_wanted = wanted;
    }

    /// Sends input to the window in front, in this order. Without one there is
    /// nobody to hear it.
    fn say(&self, controls: impl IntoIterator<Item = ClientControl>) {
        let Some(front) = self.screen.front() else {
            return;
        };
        for control in controls {
            sent(front.uplink().send(control));
        }
    }

    /// The app leaves the screen: `held` while its connections are kept for a
    /// moment. The host must not think that somebody looks.
    pub(crate) fn leave_screen(&mut self, held: bool, cx: &mut Context<Self>) {
        self.let_go(cx);
        if held {
            self.hidden = true;
            self.tell_sight();
            return;
        }
        self.paused = true;
        if let Some(link) = &self.link {
            link.pause();
        }
    }

    pub(crate) fn return_to_screen(&mut self, cx: &mut Context<Self>) {
        self.paused = false;
        if let Some(link) = &self.link {
            link.resume();
        }
        self.hidden = false;
        self.tell_sight();
        // A card that was under something of the system has to be read anew, and
        // no finger is left of those that were down. This holds for the sheets too.
        question::returned(cx);
        cx.notify();
    }

    /// Tells the host whether somebody looks, if it believes something else. That
    /// is about the connection: the windows in front can be others by now, or
    /// none may have a picture, and a host that still thinks that nobody looks
    /// paints nothing.
    fn tell_sight(&mut self) {
        let Some(uplink) = self.link.as_ref().and_then(Link::uplink) else {
            return;
        };
        let connection = uplink.connection();
        // A new one begins with somebody who looks.
        let told = self.sight.0 != connection || self.sight.1;
        let on = !self.hidden;
        // The message names a window, so it waits until there is one.
        let windows = Some(self.screen.windows());
        let windows = windows.filter(|_| self.screen.connection() == connection);
        if let Some(front) = windows.and_then(<[_]>::last).filter(|_| told != on) {
            let win = front.win;
            sent(uplink.send(ClientControl::Visible { win, on }));
            self.sight = (connection, on);
        }
    }

    /// Nothing stays pressed: another sheet has the keys, or the app is no
    /// longer in front and will not hear a finger lift.
    pub(crate) fn let_go(&mut self, cx: &mut Context<Self>) {
        self.gate.start_over();
        self.release_pointer();
        self.release_keys();
        self.watch_repeat(cx);
        cx.notify();
    }

    /// The surface closes: the textures go back to the atlas. The link ends
    /// when the view is dropped.
    pub(crate) fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.let_go(cx);
        self.listening = None;
        self.link = None;
        self.kitchen = kitchen::Kitchen::default();
        self.store.clear(window);
        self.files = None;
        self.drop_viewer(window, cx);
        self.close_gallery(window, cx);
        crate::qa_ax::report("remote", || serde_json::Value::Null);
    }

    /// The picture is a memory: the link is lost, or the host has said that it
    /// shows no newer one.
    fn stands_still(&self) -> bool {
        !self.screen.is_live() || self.notice.said.is_some()
    }

    /// Where a window's picture is painted. Everything that has to do with a
    /// place on the picture asks here, so it cannot disagree with the painting.
    fn place_of(&self, win: u32) -> Option<Placement> {
        let layers = self.screen.layers().iter();
        let shown = layers.rev().find(|shown| shown.window() == win)?;
        Some(Placement::new(self.fit.as_ref()?, shown.scene()))
    }

    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        window.paint_quad(fill(bounds, rgb(color::BACKGROUND)));
        let Some(fit) = self.fit else {
            return;
        };
        let start = Instant::now();
        let layers = self.screen.layers();
        let scale = window.scale_factor();
        let [wide, high] = [bounds.size.width, bounds.size.height].map(|side| {
            // Of the surface itself, whatever size a window says it has.
            (f32::from(side) * scale).round() as u64
        });
        let epochs = layers.iter().map(|shown| shown.epoch()).collect();
        self.store.next_picture(epochs, wide * high);
        self.omitted = 0;
        self.paints += 1;
        for shown in layers {
            let place = Placement::new(&fit, shown.scene());
            let (scene, epoch) = (shown.scene(), shown.epoch());
            self.omitted += paint::paint(scene, epoch, &place, &mut self.store, window);
        }
        if self.stands_still() {
            for shown in layers {
                let place = paint::bounds_of(Placement::new(&fit, shown.scene()).bounds);
                let scrim = fill(place, gpui::Hsla::from(tint::POPOVER_SCRIM));
                window.paint_layer(place, |window| window.paint_quad(scrim));
            }
        }
        if self.store.end_picture(window) {
            window.request_animation_frame();
        }
        if self.screen.is_live() {
            for shown in layers {
                shown.painted();
            }
        }
        if self.paint_caret(window, cx) {
            window.invalidate_character_coordinates();
        }
        self.report(start.elapsed(), cx);
    }

    /// The Simulator's checks press the picture by this name.
    fn picture_mark(&self) -> Option<gpui::Div> {
        let mark = crate::qa_ax::mark(crate::qa_ax::ids::REMOTE_PICTURE, "Picture")?;
        let front = self.screen.layers().first()?;
        let place = Placement::new(self.fit.as_ref()?, front.scene()).bounds;
        let place = paint::bounds_of(place);
        let own = div()
            .absolute()
            .left(place.origin.x)
            .top(place.origin.y)
            .w(place.size.width)
            .h(place.size.height);
        Some(own.child(mark))
    }

    /// For the Simulator's checks.
    fn report(&self, took: Duration, cx: &App) {
        crate::qa_ax::report("remote", || {
            let front = self.screen.layers().last();
            serde_json::json!({
                "status": self.status.to_string(),
                "live": self.screen.is_live(),
                "windows": self.screen.layers().iter().map(|shown| shown.window()).collect::<Vec<_>>(),
                "epoch": front.map(|shown| shown.epoch()),
                "frame": front.map(|shown| shown.frame().id),
                "operations": front.map(|shown| shown.scene().ops.len()),
                "omitted": self.omitted,
                "paints": self.paints,
                "textures": self.store.len(),
                "texture_bytes": self.store.bytes(),
                "paint_us": took.as_micros() as u64,
                "accepts_text": self.keys.wants_keyboard(),
                "noted": self.around.is_noted,
                "caret": self.ime.caret().map(rectangle),
                "picture": self.fit.map(|fit| {
                    let bounds = fit.bounds;
                    [bounds.x, bounds.y, bounds.width, bounds.height]
                }),
                "gallery": self.gallery_report(cx),
            })
        });
    }
}

fn rectangle(bounds: Bounds<Pixels>) -> [f32; 4] {
    [
        bounds.origin.x,
        bounds.origin.y,
        bounds.size.width,
        bounds.size.height,
    ]
    .map(f32::from)
}

impl Render for RemoteSurface {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.arrange(window, cx);
        let dark = is_dark(window);
        if let Some(link) = &self.link {
            link.set_appearance(dark, cx.reduce_motion());
        }
        let entity = cx.entity();
        let picture = canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds, hitbox, window, cx| {
                let focus = entity.read(cx).focus.clone();
                entity.update(cx, |this, cx| {
                    window.set_cursor_style(this.cursor, &hitbox);
                    this.paint(bounds, window, cx);
                });
                pointer::listen(&entity, &hitbox, window);
                let handler = gpui::ElementInputHandler::new(bounds, entity);
                window.handle_input(&focus, handler, cx);
            },
        )
        .absolute()
        .size_full();
        // The scroll container never moves. It is behind the picture for one
        // thing: a step of a fling that reaches it ends the fling, which GPUI
        // allows only to its own containers.
        let behind = div()
            .id("remote-window-edge")
            .absolute()
            .size_full()
            .overflow_scroll()
            .child(div().size_full().child(picture))
            .children(self.render_voice(window))
            .children(self.picture_mark());
        div()
            .id("remote-window")
            .debug_selector(|| "remote-window".into())
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(rgb(color::BACKGROUND))
            .text_color(rgb(color::TEXT))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .on_key_up(cx.listener(Self::key_up))
            .on_modifiers_changed(cx.listener(Self::modifiers_changed))
            .child(question::ear(&cx.entity()))
            .child(behind)
            .child(self.render_bar(cx))
            .children(self.render_key_row(window, cx))
            .children(self.render_gallery(cx))
            .children(self.render_files(cx))
            .children(self.render_viewer(cx))
            .children(self.render_notice(cx))
    }
}

/// What tests of the app ask.
#[cfg(test)]
impl RemoteSurface {
    #[cfg(not(target_os = "ios"))]
    pub(crate) fn status(&self) -> Status {
        self.status
    }

    pub(crate) fn painted(&self) -> u64 {
        self.paints
    }

    /// Says this to the host, whatever is on the screen.
    pub(crate) fn say_to_host(
        &self,
        control: ClientControl,
    ) -> Option<yebisu_scene_client::Result<()>> {
        let uplink = self.link.as_ref().and_then(Link::uplink)?;
        Some(uplink.send(control))
    }

    /// Which of the stand-in host's pictures is live and in front.
    pub(crate) fn shade(&self) -> Option<u8> {
        let front = self.screen.front()?;
        tests::support::shade(front)
    }
}

/// Waits for the link's bell for as long as the surface and the link live.
fn listen(bell: Doorbell, window: &Window, cx: &mut Context<RemoteSurface>) -> Task<()> {
    cx.spawn_in(window, async move |weak, cx| {
        while bell.rung().await {
            let read = weak.update_in(cx, |this, window, cx| this.read_news(window, cx));
            if read.is_err() {
                break;
            }
        }
    })
}

/// A message that a connection did not take is lost with it, which the bar says.
fn sent(result: yebisu_scene_client::Result<()>) {
    use yebisu_scene_client::Error;
    match result {
        Ok(()) | Err(Error::Offline | Error::Full(_)) => {}
        Err(error) => tracing::warn!(%error, "remote window input refused"),
    }
}

pub(crate) fn is_dark(window: &Window) -> bool {
    use gpui::WindowAppearance::{Dark, VibrantDark};
    matches!(window.appearance(), Dark | VibrantDark)
}

/// Opens a surface as a view of its own.
pub(crate) fn open(
    host: impl Into<SharedString>,
    dial: Dial,
    cx: &mut App,
) -> gpui::Entity<RemoteSurface> {
    cx.new(|cx| RemoteSurface::new(host, dial, Timing::default(), cx))
}

/// Opens one that asks for this size whatever the window has: a recording has
/// only one.
#[cfg(any(test, all(target_os = "ios", target_abi = "sim")))]
pub(crate) fn open_sized(
    host: impl Into<SharedString>,
    dial: Dial,
    viewport: Viewport,
    cx: &mut App,
) -> gpui::Entity<RemoteSurface> {
    cx.new(|cx| RemoteSurface {
        fixed: Some(viewport),
        ..RemoteSurface::new(host, dial, Timing::default(), cx)
    })
}

#[cfg(test)]
#[path = "remote_scene_tests/mod.rs"]
pub(crate) mod tests;
