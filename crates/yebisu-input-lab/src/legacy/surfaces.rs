//! What opens over the terminal and closes again: Find, the palette and the
//! sheets. Each has its own way to take the keys and to give them back.
use super::{Focus, Legacy, World, retirement::PALETTE_REASON, terminal::Destination, text::Input};
use crate::{
    app::{App, Link, Surface},
    machine::Out,
};

/// `FindBar` (find_view.rs:22-30) without the search itself, which never
/// blocks a key.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct FindBar {
    pub field: Input,
    /// `Search::scope`: the pane it opened on.
    pub scope: Destination,
}

/// The Add host sheet over a terminal: its Host field is `setup_input`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(super) struct Hosts {
    pub host: Input,
    pub name: Input,
}

/// The settings file path on the Appearance page.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(super) struct PathEntry {
    pub field: Option<Input>,
    /// `host_entry_generation`, `host_entry_connected`: what it opened on.
    generation: u16,
    connected: bool,
    /// `host_entry_suspended`: the app is not in front.
    suspended: bool,
}

/// `palette::Owner` (palette.rs:18-24). Host and boot do not change while a
/// lab palette lives; the generation and the selection tell the rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Owner {
    pub generation: u16,
    pub selection: u16,
    pub destination: Option<Destination>,
}

impl Owner {
    /// palette.rs:32-39.
    pub fn admits_reopen(&self, current: &Owner) -> bool {
        self == current
            || current.destination.is_none()
                && self.generation == current.generation
                && self.selection == current.selection
    }
}

/// palette.rs:42-60.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct PaletteSession {
    pub field: Input,
    pub owner: Owner,
    pub native_ready: bool,
    /// `retired_origin`: the text view is still the one it opened with.
    pub origin_current: bool,
    pub retirement_prepared: bool,
    /// `retirement_frame == Some(frames)`: no draw since the field retired.
    pub undrawn: bool,
}

/// palette.rs:73-95.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(super) struct Palette {
    pub session: Option<PaletteSession>,
    pub retiring: Option<PaletteSession>,
}

impl Palette {
    pub fn is_open(&self) -> bool {
        self.session.is_some()
    }
}

/// `key_band::State` (shell/key_band/mod.rs:43-98), Control only.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(super) struct Band {
    pub destination: Option<Destination>,
    pub control: bool,
}

impl Band {
    pub fn toggle_control(&mut self, destination: Destination) {
        if self.destination.as_ref() != Some(&destination) {
            *self = Self::default();
        }
        self.destination = Some(destination);
        self.control = !self.control;
    }
    pub fn take(&mut self, destination: &Destination) -> bool {
        let previous = std::mem::take(self);
        previous.destination.as_ref() == Some(destination) && previous.control
    }
}

impl Legacy {
    /// A tap (or a menu) opens `surface`.
    pub(super) fn open_surface(&mut self, surface: Surface, w: &mut World<'_>) {
        if self.is_open(surface) {
            return;
        }
        if surface == Surface::Settings && !self.settings_reachable(w) {
            w.out.push(Out::Gone(surface));
            return;
        }
        match surface {
            Surface::Find => self.open_find(w),
            Surface::Palette => {
                self.toggle_palette(w);
            }
            Surface::Search | Surface::Rename => self.open_native(surface, w),
            Surface::Hosts => self.open_hosts(w),
            Surface::Forward => self.open_forward_sheet(w),
            Surface::NewSpace => self.open_new_space(w),
            Surface::Settings => self.begin_settings_modal(w),
        }
        if !self.is_open(surface) {
            w.out.push(Out::Gone(surface));
        }
    }

    /// Whether a tap reaches the Settings button. The sheets cover it; a tap
    /// outside the palette or a native field closes that and does nothing
    /// else (palette/view.rs:318-336). The Find bar covers nothing.
    fn settings_reachable(&mut self, w: &mut World<'_>) -> bool {
        if self.palette.is_open() {
            self.close_palette(w);
            w.out.push(Out::Gone(Surface::Palette));
            return false;
        }
        if let Some(native) = &self.native {
            let surface = native.surface;
            if !native.closing() {
                self.close_native(false, w);
                w.out.push(Out::Gone(surface));
            }
            return false;
        }
        !self.sheet_open()
    }

    /// Its own button (or a tap outside it) closed the top surface.
    pub(super) fn close_surface(&mut self, w: &mut World<'_>) {
        let closed = Surface::ALL
            .into_iter()
            .find(|surface| self.is_open(*surface) && !w.app.is_open(*surface));
        match closed {
            Some(Surface::Find) => self.close_find(false, w),
            Some(Surface::Palette) => self.close_palette(w),
            Some(Surface::Search | Surface::Rename) => self.close_native(false, w),
            Some(Surface::Hosts) => self.close_hosts(w),
            Some(Surface::Forward) => self.close_forward_sheet(w),
            Some(Surface::NewSpace) => self.close_new_space(w),
            Some(Surface::Settings) => self.end_settings_modal(w),
            None => {}
        }
    }

    pub(super) fn tap_on_field(&mut self, surface: Surface, field: u8, w: &mut World<'_>) {
        match (surface, field) {
            (Surface::Find, _) if self.find.is_some() => self.focus = Focus::Find,
            (Surface::Palette, _) if self.palette.is_open() => self.focus = Focus::Palette,
            (Surface::Hosts, 0) if self.hosts.is_some() => self.focus = Focus::App,
            (Surface::Hosts, _) if self.hosts.is_some() => self.focus = Focus::Name,
            (Surface::Forward, _) if self.forward.is_some() => self.focus = Focus::Port,
            (Surface::Settings, _) if self.host_entry_current(w.app) => self.focus = Focus::Path,
            _ => return,
        }
        w.keyboard();
    }

    // Find.

    /// find_view.rs:54-67 `available`, with a host that can search.
    fn find_available(&self, app: &App) -> bool {
        !self.view().navigating && self.find_scope(app).is_some()
    }
    /// find/adapter.rs:17-41: none on a popup.
    fn find_scope(&self, app: &App) -> Option<Destination> {
        self.destination(app)
            .filter(|destination| destination.term.name != crate::app::Name::Popup)
    }

    /// find_view.rs:85-179. The mailbox is never busy here.
    pub(super) fn open_find(&mut self, w: &mut World<'_>) {
        if self.find.is_some() {
            self.focus = Focus::Find;
            w.keyboard();
            return;
        }
        let Some(scope) = self
            .find_scope(w.app)
            .filter(|_| self.find_available(w.app))
        else {
            w.status("search unavailable");
            return;
        };
        self.handoff.cancel();
        self.retire_palette();
        self.input_mut().detach();
        self.focus = Focus::Find;
        w.keyboard();
        self.find = Some(FindBar {
            field: Input::default(),
            scope,
        });
    }

    /// find_view.rs:180-197.
    fn retire_find(&mut self) -> bool {
        if self.find.take().is_none() {
            return false;
        }
        self.find_handoff.undrawn = true;
        // The field's last handle goes with the bar.
        if self.focus == Focus::Find {
            self.focus = Focus::Nobody;
        }
        self.input_mut().detach();
        self.fence_find_handoff();
        true
    }

    /// find_view.rs:221-236. `by_key`: inside the KeyDown of Escape.
    pub(super) fn close_find(&mut self, by_key: bool, w: &mut World<'_>) {
        if !self.retire_find() {
            return;
        }
        self.refresh_terminal_input(w.app);
        self.focus = Focus::Terminal;
        self.request_find_retirement(by_key, w);
    }

    /// find_view.rs:237-266: Find closes itself when its pane went away.
    pub(super) fn poll_find(&mut self, w: &mut World<'_>) {
        let Some(bar) = &self.find else {
            return;
        };
        let valid = !self.view().navigating && self.find_scope(w.app).as_ref() == Some(&bar.scope);
        if !valid {
            self.retire_find();
            self.view_mut().needs_focus = true;
            w.out.push(Out::Gone(Surface::Find));
        }
    }

    // The palette.

    /// palette/controller.rs:466-486.
    pub(super) fn palette_owner(&self, app: &App) -> Owner {
        Owner {
            generation: self.view().generation,
            selection: self.selection,
            destination: self.destination(app),
        }
    }

    /// actions.rs:158-171: a popup or a composition takes the shortcuts away.
    pub(super) fn catalog_context_available(&self, app: &App) -> bool {
        !(app.link == Link::Up && app.popup) && self.input().composition.text.is_empty()
    }

    /// palette/controller.rs:144-308. The window is large enough. Returns
    /// whether it was not refused.
    pub(super) fn toggle_palette(&mut self, w: &mut World<'_>) -> bool {
        if self.palette.is_open() {
            self.close_palette(w);
            return true;
        }
        let owner = self.palette_owner(w.app);
        let reopening = self.palette.retiring.as_ref().is_some_and(|retiring| {
            retiring.retirement_prepared
                && retiring.owner.admits_reopen(&owner)
                && (!w.connected() || self.view().navigating)
        });
        if self.palette.retiring.is_some() && !reopening {
            // `Err(PaletteUiContext)`.
            w.status("command palette unavailable");
            return false;
        }
        let focused =
            self.focus == Focus::Terminal || (reopening && self.focus == Focus::RetiredPalette);
        if !self.active
            || self.input_modal()
            || self.find.is_some()
            || self.native_field_open()
            || !focused
            || !self.catalog_context_available(w.app)
        {
            w.status("command palette unavailable in this context");
            return false;
        }
        self.handoff.cancel();
        self.input_mut().detach();
        self.palette.session = Some(PaletteSession {
            field: Input::default(),
            owner,
            native_ready: !reopening,
            origin_current: true,
            retirement_prepared: false,
            undrawn: false,
        });
        self.focus = Focus::Palette;
        w.keyboard();
        // Reopening asks for its own text view two frames later; `frame.rs`
        // draws them within the step.
        self.retirement.local_wanted = reopening;
        true
    }

    /// `Event::Close` of the field (palette/controller.rs:248-251).
    pub(super) fn close_palette_by_key(&mut self, key: &str, w: &mut World<'_>) {
        self.consumed.insert(key.to_owned());
        self.close_palette(w);
        w.out.push(Out::Gone(Surface::Palette));
    }

    /// palette/controller.rs:342-360 `close_palette_for`.
    pub(super) fn close_palette(&mut self, w: &mut World<'_>) {
        if !self.palette.is_open() {
            return;
        }
        self.retire_palette_in_window();
        self.view_mut().restore_keys = true;
        self.restore_terminal_keys(w);
    }

    /// palette/controller.rs:362-378.
    pub(super) fn retire_palette_in_window(&mut self) {
        let Some(session) = &mut self.palette.session else {
            return;
        };
        session.field = Input::default();
        session.retirement_prepared = true;
        session.undrawn = true;
        self.retire_palette();
        self.input_mut().fence();
        self.retirement.reason = Some(PALETTE_REASON);
    }

    /// palette.rs:90-95 `PaletteState::retire`.
    pub(super) fn retire_palette(&mut self) {
        if let Some(session) = self.palette.session.take() {
            self.palette.retiring = Some(session);
            if self.focus == Focus::Palette {
                self.focus = Focus::RetiredPalette;
            }
        }
    }

    /// palette/controller.rs:380-465 for a command that changes nothing in
    /// the terminal (Reset Zoom); which row the typed text finds is not in
    /// the lab. `Palette -> Find` is there in the code but needs that row.
    pub(super) fn activate_palette(&mut self, w: &mut World<'_>) {
        let owner = self.palette_owner(w.app);
        if self
            .palette
            .session
            .as_ref()
            .is_some_and(|session| session.owner == owner)
        {
            self.consumed.insert("enter".into());
        }
        self.close_palette(w);
        w.out.push(Out::Gone(Surface::Palette));
    }

    /// palette/controller.rs:52-118.
    pub(super) fn reconcile_palette(&mut self, w: &mut World<'_>) {
        if let Some(retiring) = &mut self.palette.retiring
            && !retiring.retirement_prepared
        {
            retiring.field = Input::default();
            retiring.retirement_prepared = true;
            retiring.undrawn = true;
            self.input_mut().fence();
            self.retirement.reason = Some(PALETTE_REASON);
            self.view_mut().restore_keys = true;
        }
        if self.palette.retiring.as_ref().is_some_and(|retiring| {
            retiring.retirement_prepared
                && !retiring.undrawn
                && !self.input().requires_gesture()
                && self.retirement.reason.is_none()
        }) {
            self.drop_retiring();
        }
        let owner = self.palette_owner(w.app);
        let Some(session) = &self.palette.session else {
            return;
        };
        let invalid = session.owner != owner
            || self.focus != Focus::Palette
            || self.input_modal()
            || self.find.is_some()
            || self.native.is_some()
            || !self.active;
        if !invalid {
            return;
        }
        if self.active && !self.input_modal() {
            self.close_palette(w);
        } else {
            self.retire_palette_in_window();
            self.view_mut().restore_keys = true;
        }
        w.out.push(Out::Gone(Surface::Palette));
    }

    pub(super) fn drop_retiring(&mut self) {
        self.palette.retiring = None;
        if self.focus == Focus::RetiredPalette {
            self.focus = Focus::Nobody;
        }
    }

    // The sheets.

    /// shell/footer/keys.rs:84-98 `take_terminal_input`.
    fn take_terminal_input(&mut self) {
        self.retire_palette();
        self.consumed.clear();
        self.input_mut().detach();
        self.input_mut().fence();
        self.handoff.sync(None);
        self.handoff.cancel();
        self.view_mut().needs_focus = false;
    }

    /// shell/footer/keys.rs:100-121. Escape inside a KeyDown and a tap on
    /// Cancel are the same to it.
    fn return_keys_to_terminal(&mut self, w: &mut World<'_>) {
        if self.input_modal() {
            return;
        }
        self.refresh_terminal_input(w.app);
        if self.input().ready {
            self.focus = Focus::Terminal;
            w.keyboard();
            self.request_text_retirement(w);
        } else if self.find.is_some() {
            self.focus = Focus::Find;
            w.keyboard();
        } else {
            self.focus = Focus::App;
        }
    }

    /// Footer Hosts (shell/footer.rs:137-140), then Add host: the Host field
    /// follows `Smoke::focus`, which the sheet already has.
    fn open_hosts(&mut self, w: &mut World<'_>) {
        // `hosts_sheet_takes_input` (hosts_sheet/actions.rs:9-17) and
        // `hand_keys_to_sheet` (footer/keys.rs:58-67).
        self.hosts = Some(Hosts::default());
        self.take_terminal_input();
        self.focus = Focus::App;
        // `hosts_open_add` takes the input once more.
        self.input_mut().detach();
        self.input_mut().fence();
        let _ = w;
    }

    /// Cancel: `hosts_close` (hosts_sheet/actions.rs:41-61), then
    /// `return_keys_to_terminal` (hosts_sheet/view.rs:786-789).
    fn close_hosts(&mut self, w: &mut World<'_>) {
        self.hosts = None;
        self.unfocus(&[Focus::Name]);
        self.view_mut().needs_focus = true;
        self.return_keys_to_terminal(w);
    }

    /// shell/forward_sheet.rs:115-155.
    fn open_forward_sheet(&mut self, w: &mut World<'_>) {
        if self.input_modal() {
            return;
        }
        self.retire_palette_in_window();
        self.forward = Some(Input::default());
        self.take_terminal_input();
        self.focus = Focus::Port;
        w.keyboard();
    }

    /// shell/forward_sheet.rs:158-166.
    pub(super) fn close_forward_sheet(&mut self, w: &mut World<'_>) {
        self.forward = None;
        self.unfocus(&[Focus::Port]);
        self.return_keys_to_terminal(w);
    }

    /// shell/forward_sheet.rs:168-200: a port starts and closes the sheet,
    /// anything else keeps it open with a reason.
    pub(super) fn submit_forward(&mut self, w: &mut World<'_>) {
        let port = self
            .forward
            .as_ref()
            .and_then(|port| port.text.parse::<u16>().ok())
            .is_some_and(|port| port != 0);
        if port {
            self.close_forward_sheet(w);
            w.out.push(Out::Gone(Surface::Forward));
        }
    }

    /// shell/herdr2_frame/new_space.rs:107-149. The focus moves at the next
    /// draw (`prepare_new_space`).
    fn open_new_space(&mut self, w: &mut World<'_>) {
        if self.input_modal() {
            return;
        }
        self.transition(w, |this, _| {
            this.input_mut().detach();
            this.input_mut().fence();
            this.view_mut().needs_focus = false;
            this.retire_palette();
            this.consumed.clear();
            this.handoff.sync(None);
            this.handoff.cancel();
            this.new_space = true;
        });
    }

    /// new_space.rs:155-160.
    pub(super) fn close_new_space(&mut self, w: &mut World<'_>) {
        self.new_space = false;
        self.unfocus(&[Focus::NewSpace]);
        self.return_keys_to_terminal(w);
        if w.app.is_open(Surface::NewSpace) {
            w.out.push(Out::Gone(Surface::NewSpace));
        }
    }

    // Settings.

    /// settings_sheet.rs:37-95. The sheet opens on the page it was left on;
    /// the lab's is Appearance, which has the path field.
    pub(super) fn begin_settings_modal(&mut self, w: &mut World<'_>) {
        if self.settings {
            return;
        }
        self.settings = true;
        self.focus = Focus::Settings;
        self.open_host_entry(w.app);
        self.retire_palette();
        self.consumed.clear();
        self.input_mut().detach();
        self.input_mut().fence();
        self.handoff.sync(None);
        self.handoff.cancel();
        self.view_mut().needs_focus = false;
    }

    /// settings_sheet.rs:127-156. It does not know of an open Find bar.
    pub(super) fn end_settings_modal(&mut self, w: &mut World<'_>) {
        if !self.settings {
            return;
        }
        self.retire_host_entry();
        self.settings = false;
        self.unfocus(&[Focus::Settings]);
        self.refresh_terminal_input(w.app);
        if self.input().ready {
            self.focus = Focus::Terminal;
            w.keyboard();
            self.request_text_retirement(w);
        } else {
            self.focus = Focus::App;
        }
    }

    /// p15_settings_view/editor_view.rs:21-72.
    fn open_host_entry(&mut self, app: &App) {
        self.retire_host_entry();
        if self.path.suspended {
            return;
        }
        self.path.generation = self.view().generation;
        self.path.connected = app.link != Link::Down;
        self.path.field = Some(Input::default());
    }

    /// editor_view.rs:133-142: the field goes and the focus with it.
    fn retire_host_entry(&mut self) {
        self.path.field = None;
        self.unfocus(&[Focus::Path]);
    }

    /// editor_view.rs:74-86.
    pub(super) fn host_entry_current(&self, app: &App) -> bool {
        self.settings
            && self.path.field.is_some()
            && !self.path.suspended
            && self.path.generation == self.view().generation
            && self.path.connected == (app.link != Link::Down)
    }

    /// editor_view.rs:105-124, once per draw.
    pub(super) fn reconcile_host_entry(&mut self, app: &App) {
        if self.path.field.is_some() && !self.host_entry_current(app) {
            self.retire_host_entry();
        }
        if self.settings && !self.path.suspended && self.path.field.is_none() {
            self.open_host_entry(app);
        }
    }

    /// app.rs:291-299: the app left the front, or is back.
    pub(super) fn suspend_host_entry(&mut self, suspended: bool) {
        self.path.suspended = suspended;
        if suspended {
            self.retire_host_entry();
        }
    }

    pub(super) fn settle_path(&mut self) {
        let current = self.view().generation;
        self.path.generation = u16::from(self.path.generation == current);
    }

    /// GPUI blurs the window when the focused handle is dropped
    /// (gpui app.rs:2230-2260).
    fn unfocus(&mut self, gone: &[Focus]) {
        if gone.contains(&self.focus) {
            self.focus = Focus::Nobody;
        }
    }
}
