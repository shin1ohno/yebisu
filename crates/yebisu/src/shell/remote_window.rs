//! Opens, places and closes a remote window (docs/remote-scene.md). It takes the
//! whole window in place of the terminal's screen; sheets and notifications stay
//! above it.
//!
//! While it is open the terminal receives nothing: the surface holds the window
//! focus and the terminal's input is detached and fenced, as for the Hosts sheet
//! (`KeyOwner::RemoteWindow`, `footer/keys.rs`). While none is open this module
//! does no more than look at one `Option` per frame.
use crate::{
    app::Smoke,
    layout::Size,
    remote_scene::{self, Around, Dial, RemoteSurface, SurfaceEvent, files::Places},
    shell::{fit, key_band::bar::Placement},
};
use gpui::{
    AnyElement, AnyView, AppLifecyclePhase, Context, Entity, IntoElement, StyleRefinement,
    Styled as _, Subscription, Window,
};
use std::collections::HashMap;
use yebisu_scene_client::Insets;

/// The open remote window.
pub(crate) struct Open {
    surface: Entity<RemoteSurface>,
    /// The host's SSH destination.
    host: String,
    _events: Subscription,
}

/// Makes what dials a host.
type Dialler = Box<dyn Fn(&str) -> Dial>;

#[derive(Default)]
pub(crate) struct RemoteWindowState {
    open: Option<Open>,
    /// Folders of each host where the person chose files, until yebisu ends.
    places: HashMap<String, Places>,
    /// The person wants none (Settings, Connection).
    pub(crate) is_off: bool,
    /// What dials instead of SSH; tests set their own.
    pub(crate) dial: Option<Dialler>,
    /// Everything this module did, so a test can see that it does nothing.
    #[cfg(test)]
    pub(crate) work: usize,
}

impl std::fmt::Debug for RemoteWindowState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RemoteWindowState")
            .field("host", &self.open.as_ref().map(|open| &open.host))
            .finish_non_exhaustive()
    }
}

/// Over SSH on iPadOS. Elsewhere there is nothing to dial with.
fn ssh(host: &str) -> Dial {
    #[cfg(target_os = "ios")]
    {
        remote_scene::dial::dial(host.to_owned())
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = host;
        Box::new(|| Err(yebisu_scene_client::Fault::Unreachable))
    }
}

impl Smoke {
    pub(crate) fn remote_window_open(&self) -> bool {
        self.shell.remote_window.open.is_some()
    }

    /// The surface, for tests and the Simulator's checks.
    pub(crate) fn remote_surface(&self) -> Option<&Entity<RemoteSurface>> {
        self.shell
            .remote_window
            .open
            .as_ref()
            .map(|open| &open.surface)
    }

    /// yebisu's name of the host of the open remote window.
    fn remote_window_name(&self) -> String {
        let open = self.shell.remote_window.open.as_ref();
        open.map_or_else(String::new, |open| {
            self.setup.host_name(&open.host).display().to_owned()
        })
    }

    /// Opens the windows that the saved host `host` runs, on this whole window.
    /// Another sheet or remote window open, a host no longer saved, or Settings
    /// against it, opens nothing.
    pub(crate) fn open_remote_window(
        &mut self,
        host: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let saved = self.setup.hosts.iter().any(|saved| saved == host);
        if !saved || self.input_modal() || self.shell.remote_window.is_off {
            return;
        }
        let dial = match &self.shell.remote_window.dial {
            Some(dial) => dial(host),
            None => ssh(host),
        };
        let name = self.setup.host_name(host).display().to_owned();
        self.show_remote_window(host, window, cx, |cx| remote_scene::open(name, dial, cx));
    }

    fn show_remote_window(
        &mut self,
        host: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
        surface: impl FnOnce(&mut Context<Self>) -> Entity<RemoteSurface>,
    ) {
        if self.input_modal() || self.terminal.reconnect.suspended {
            return;
        }
        self.retire_palette_in_window(cx);
        self.shell.sidebar.long_press = None;
        self.terminal.report_surface_focus(false);
        let surface = surface(cx);
        if let Some(places) = self.shell.remote_window.places.get(host) {
            let places = places.clone();
            surface.update(cx, |surface, _| surface.places = places);
        }
        let events = cx.subscribe_in(&surface, window, |this, _, event, window, cx| match event {
            SurfaceEvent::Close => this.close_remote_window(window, cx),
            SurfaceEvent::Notice(text) => {
                this.notifications.set_status(text.clone());
                cx.notify();
            }
            SurfaceEvent::Notify { words, tag } => {
                let name = this.remote_window_name();
                this.notify_for_host(&name, words.clone(), tag.clone(), cx);
            }
            SurfaceEvent::NotifyEnd(tag) => this.end_notification_of_host(tag, cx),
            SurfaceEvent::Sound(source) => this.play_for_host(source.clone()),
            SurfaceEvent::SoundEnd => this.end_host_sound(),
            SurfaceEvent::Badge(count) => this.show_host_badge(*count),
        });
        self.shell.remote_window.open = Some(Open {
            surface,
            host: host.to_owned(),
            _events: events,
        });
        crate::diagnostics::record("remote_window_opened");
        self.hand_keys_to_remote(window, cx);
        cx.notify();
    }

    /// Ends the link and gives the terminal its keys back. The windows go on on
    /// the host.
    pub(crate) fn close_remote_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.shell.remote_window.open.take() else {
            return;
        };
        open.surface
            .update(cx, |surface, cx| surface.close(window, cx));
        self.forget_host_notes();
        let places = open.surface.read(cx).places.clone();
        self.shell.remote_window.places.insert(open.host, places);
        crate::diagnostics::record("remote_window_closed");
        self.return_keys_to_terminal(window, cx);
        cx.notify();
    }

    /// The remote window in place of the screen, or `None` when none is open.
    pub(crate) fn render_remote_window(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.shell.remote_window.is_off {
            self.close_remote_window(window, cx);
            return None;
        }
        let surface = self.shell.remote_window.open.as_ref()?.surface.clone();
        #[cfg(test)]
        {
            self.shell.remote_window.work += 1;
        }
        let around = self.remote_window_around(window);
        let changed = surface.update(cx, |surface, cx| surface.set_around(around, window, cx));
        // The marks of the Simulator's checks are collected while painting.
        if changed || crate::qa_ax::enabled() {
            return Some(surface.into_any_element());
        }
        // Output of the terminal behind it draws this screen again and again;
        // the picture is painted again only when it is another one.
        let whole = StyleRefinement::default().size_full();
        Some(AnyView::from(surface).cached(whole).into_any_element())
    }

    /// The height at the foot of an open remote window that a toast must not
    /// cover: its keys.
    pub(crate) fn remote_window_foot(&self, window: &Window) -> Option<f32> {
        self.shell.remote_window.open.as_ref()?;
        let width = f32::from(window.viewport_size().width);
        Some(self.remote_window_around(window).foot(width))
    }

    fn remote_window_around(&self, window: &Window) -> Around {
        let insets = self.platform_insets(window);
        let viewport = window.viewport_size();
        let size = Size::new(viewport.width.into(), viewport.height.into());
        let safe = insets.safe_area.map(|edge| f32::from(*edge).max(0.0));
        let keyboard = fit::docked_keyboard_height(size, fit::ime_keyboard(size, &insets.ime));
        let docked = fit::software_keyboard_docked(size, &insets.ime, self.text_scale.in_force);
        let placement = self.shell.fit.keyboard_placement;
        let loose = matches!(placement, Placement::Undocked | Placement::Floating);
        let controls = self.platform_window_controls(window).clearance();
        Around {
            safe_area: Insets {
                top: safe.top,
                right: safe.right,
                bottom: safe.bottom,
                left: safe.left,
            },
            keyboard,
            leading: if controls.rail_top > 0.0 {
                controls.header_leading
            } else {
                0.0
            },
            trailing: controls.tab_row_trailing,
            software_keyboard: docked || loose,
            hardware_keyboard: self.hardware_keyboard_attached(),
            is_noted: self.notifications.is_noted(),
        }
    }

    /// The app's phases, raw and as connections follow them (`reconnect.rs`):
    /// they are held for a moment after a Background.
    pub(crate) fn remote_window_lifecycle(
        &mut self,
        phase: AppLifecyclePhase,
        connections: AppLifecyclePhase,
        cx: &mut Context<Self>,
    ) {
        use AppLifecyclePhase::{Active, Background, Disconnected, Foreground, Inactive};
        let Some(open) = &self.shell.remote_window.open else {
            return;
        };
        open.surface.update(cx, |surface, cx| match connections {
            Background | Disconnected => surface.leave_screen(false, cx),
            Inactive if phase == Background => surface.leave_screen(true, cx),
            Inactive => surface.let_go(cx),
            Active => surface.return_to_screen(cx),
            Foreground => {}
        });
    }

    /// The time that connections are held after a Background is over.
    pub(crate) fn remote_window_after_grace(&mut self, cx: &mut Context<Self>) {
        if let Some(open) = &self.shell.remote_window.open {
            open.surface
                .update(cx, |surface, cx| surface.leave_screen(false, cx));
        }
    }

    /// The Simulator's check: plays the recording that the environment names.
    /// A file that cannot be read is said, and no window opens.
    #[cfg(all(target_os = "ios", target_abi = "sim"))]
    pub(crate) fn play_remote_recording(&mut self, window: &Window, cx: &mut Context<Self>) {
        use remote_scene::replay::{self, Recording};
        let Some(path) = std::env::var_os(replay::VARIABLE) else {
            return;
        };
        let read = cx
            .background_executor()
            .spawn(async move { Recording::read(&std::fs::read(path)?) });
        cx.spawn_in(window, async move |weak, cx| {
            let recording = read.await;
            let _closed = weak.update_in(cx, |this, window, cx| match recording {
                Ok(recording) => this.show_recording(recording, window, cx),
                Err(error) => {
                    eprintln!("yebisu remote recording: {error}");
                    this.settings_error = Some(error.to_string());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Plays a recording. What the surface sends is written down for the check.
    #[cfg(any(test, all(target_os = "ios", target_abi = "sim")))]
    pub(crate) fn show_recording(
        &mut self,
        recording: remote_scene::replay::Recording,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let viewport = recording.viewport;
        let writer = self.observation.clone();
        let hear = std::sync::Arc::new(move |control: &yebisu_scene_wire::ClientControl| {
            writer.record_without_waiting(serde_json::json!({
                "kind": "remote-input", "control": control,
            }));
        });
        let dial = remote_scene::replay::dial(std::sync::Arc::new(recording), hear);
        self.show_remote_window("recording", window, cx, |cx| {
            remote_scene::open_sized("Recording", dial, viewport, cx)
        });
    }
}

#[cfg(test)]
#[path = "remote_window_tests.rs"]
mod tests;
