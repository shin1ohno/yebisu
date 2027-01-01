//! UI-independent reducer. Only a coherent metadata/surface pair is displayed.
use sheprd_client::{
    ClientEvent, VersionMismatch,
    protocol::{ClientShellSnapshot, PaneSurfaceFrame, ServerMessage},
};
use std::{
    collections::VecDeque,
    sync::{Arc, OnceLock, atomic::AtomicU64},
};

pub(crate) mod cursor_hold;

#[derive(Clone, Default)]
pub(crate) struct Live {
    pub notifications: crate::notifications::Inbox,
    pub connected: bool,
    pub search: crate::find::adapter::Mailbox,
    pub read_all: Option<crate::handoff_view::select_all::Ticket>,
    /// Preserves target changes even when the latest-state mailbox skips a frame.
    pub input_epoch: u64,
    /// Herdr 2: the tab is drawn at the size it has on the computer.
    pub watching: bool,
    /// Herdr 2: the program with the keys is known to draw on the alternate
    /// screen. Its panes on `surface` never say so.
    pub alternate_screen: bool,
    /// `input_epoch` as of the last completed `apply`, readable without this
    /// mailbox's lock. Shared with Link like `version_mismatch`.
    pub published_epoch: Arc<AtomicU64>,
    pub snapshot: Option<Arc<ClientShellSnapshot>>,
    pub pending_snapshot: Option<Arc<ClientShellSnapshot>>,
    pub surface: Option<Arc<PaneSurfaceFrame>>,
    pub surface_images: Arc<sheprd_client::SurfaceImages>,
    pub pending_surface_images: Option<Arc<sheprd_client::SurfaceImages>>,
    /// Herdr 2: the pictures on `surface`, read by this app itself.
    pub pictures: Arc<[crate::terminal_painter::PlacedReady]>,
    future_surface: Option<Arc<PaneSurfaceFrame>>,
    /// `surface` while it is drawn with a cursor just hidden.
    held_surface: Option<cursor_hold::HeldSurface>,
    pub keyboard_report_all: bool,
    pub status: String,
    /// Shared with Link and retired inboxes; UI polling cannot lose a stop.
    pub version_mismatch: Arc<OnceLock<VersionMismatch>>,
    pub capabilities: Vec<String>,
    pub methods: Vec<String>,
    pub version: String,
    pub boot: Option<String>,
    pub clipboard: VecDeque<String>,
    /// Herdr 2 panes whose program asked for the clipboard, each once.
    pub clipboard_asks: Vec<String>,
    pub pending_request: Option<String>,
    /// The one rename in flight and Herdr's answer, apart from navigation's
    /// `pending_request` so navigation goes on while it waits (issue #143).
    pub rename: Option<crate::shell::rename::RenameTicket>,
    /// The `pane.scroll` of a dragged scroll thumb until Herdr answers it: the
    /// link has one request on its way at a time, and what is typed waits too.
    pub scroll_request: Option<String>,
    pub failed_request: Option<String>,
    /// One correlated receipt survives later focus snapshots until the next move.
    pub completed_request: Option<String>,
    pub navigation: Option<crate::board::Navigation>,
    /// Reader-side history survives coalescing and focus moving on again.
    pub observed_navigation: Option<(String, u64)>,
    /// The last space Herdr said it made, by the request that asked for it.
    pub created_space: Option<(String, String)>,
    pub dirty: bool,
    /// The link's `output`: whoever replaces a mailbox's state keeps it.
    pub output: Arc<crate::output_wake::Output>,
    /// L66: the one `pane.link.resolve` in flight and Herdr's answer.
    pub link_resolve: crate::terminal_links::resolve::Mailbox,
}

pub(crate) fn coherent(snapshot: &ClientShellSnapshot, surface: &PaneSurfaceFrame) -> bool {
    snapshot.boot_id == surface.boot_id && snapshot.revision == surface.projection_revision
}

impl Live {
    /// Forgets what programs copied and asked for and nobody took.
    pub fn drop_clipboard(&mut self) {
        self.clipboard.clear();
        self.clipboard_asks.clear();
    }
    pub fn begin_navigation(&mut self, navigation: Option<crate::board::Navigation>) {
        self.pending_request = navigation.as_ref().map(|n| n.request.clone());
        self.navigation = navigation;
        self.completed_request = None;
        self.failed_request = None;
        self.observed_navigation = None;
        self.observe_navigation();
    }
    fn observe_navigation(&mut self) {
        if let Some(nav) = &self.navigation
            && let Some(s) = self.pending_snapshot.as_ref().or(self.snapshot.as_ref())
            && nav.matches(s)
            && self.observed_navigation.is_none()
        {
            self.observed_navigation = Some((nav.request.clone(), s.revision));
        }
    }

    pub fn apply(&mut self, event: ClientEvent) {
        let before = crate::terminal_input::destination(self, 0);
        self.dirty = true;
        match event {
            ClientEvent::Connected(welcome) => {
                crate::diagnostics::record("connected");
                self.connected = true;
                self.capabilities = welcome.capabilities;
                self.methods = welcome.methods;
                self.version = welcome.server_version;
                self.status = "Connected".into();
            }
            ClientEvent::Snapshot(snapshot) => {
                self.receive_snapshot(snapshot);
                self.observe_navigation();
            }
            ClientEvent::Surface(surface) => self.receive_surface(surface),
            ClientEvent::SurfaceImages(images) => {
                self.pending_surface_images = Some(images);
            }
            ClientEvent::Response {
                request_id,
                response,
            } => {
                crate::find::adapter::receive(self, &request_id, &response);
                crate::terminal_links::resolve::receive(self, &request_id, &response);
                crate::handoff_view::select_all::receive(self, &request_id, &response);
                if let Some(id) = crate::shell::space_groups::created_space(&response) {
                    self.created_space = Some((request_id.clone(), id));
                }
                self.scroll_request.take_if(|asked| *asked == request_id);
                if crate::shell::rename::RenameTicket::answer(
                    &mut self.rename,
                    &request_id,
                    &response,
                ) {
                    if response.get("error").is_some() {
                        crate::diagnostics::record("command_rejected");
                    }
                } else if self.pending_request.as_ref() == Some(&request_id) {
                    self.pending_request = None;
                    if let Some(error) = response.get("error") {
                        crate::diagnostics::record("command_rejected");
                        self.failed_request = Some(request_id);
                        self.status = format!("Navigation rejected: {error}");
                    } else {
                        self.completed_request = Some(request_id);
                    }
                }
            }
            ClientEvent::CommandRejected { request_id, reason } => {
                self.scroll_request
                    .take_if(|asked| Some(&*asked) == request_id.as_ref());
                // A rename's rejection is its own: the status bar's text and
                // navigation's slot stay as they are.
                if crate::shell::rename::RenameTicket::reject(
                    &mut self.rename,
                    request_id.as_deref(),
                    &reason.to_string(),
                ) {
                    crate::diagnostics::record("command_rejected");
                } else {
                    self.reject_command(request_id, reason.to_string());
                }
            }
            ClientEvent::VersionMismatch(mismatch) => {
                crate::diagnostics::record("version_mismatch");
                self.status = format!("Version mismatch: {mismatch:?}");
                let _ = self.version_mismatch.set(mismatch);
                self.surface = None;
            }
            ClientEvent::Disconnected { reason, ssh: _ } => {
                self.notifications.clear();
                crate::diagnostics::record("disconnected");
                self.connected = false;
                self.search.clear();
                self.rename = None;
                self.scroll_request = None;
                if self.version_mismatch.get().is_none() {
                    self.status = format!("Disconnected: {reason}");
                }
                self.surface = None;
                self.future_surface = None;
                self.pending_snapshot = None;
                self.keyboard_report_all = false;
                self.drop_clipboard();
                self.surface_images = Arc::default();
                self.pending_surface_images = None;
            }
            ClientEvent::Message(message) => match message {
                ServerMessage::SemanticNotification(event) => {
                    let now = std::time::Instant::now();
                    let captured = crate::notifications::Event::capture(self, event, now);
                    self.notifications.push(captured, now);
                }
                ServerMessage::ClientShellKeyboardReportAll { enabled } => {
                    self.keyboard_report_all = enabled
                }
                ServerMessage::Clipboard { data } => {
                    if let Some(text) = crate::osc52::decode(&data) {
                        if self.clipboard.len() == crate::osc52::MAX_PENDING {
                            self.clipboard.pop_front();
                        }
                        self.clipboard.push_back(text);
                    } else if crate::osc52::oversized(&data) {
                        self.status = "Not copied: the text is over 2 MiB".into();
                    }
                }
                ServerMessage::Welcome { .. }
                | ServerMessage::Terminal(_)
                | ServerMessage::Graphics { .. }
                | ServerMessage::ServerShutdown { .. }
                | ServerMessage::Notify { .. }
                | ServerMessage::WindowTitle { .. }
                | ServerMessage::ReloadSoundConfig
                | ServerMessage::MouseCapture { .. }
                | ServerMessage::TerminalBell { .. }
                | ServerMessage::GraphicsFile { .. }
                | ServerMessage::GraphicsTransmissionRetired { .. }
                | ServerMessage::ClientShellSnapshot(_)
                | ServerMessage::PaneSurface(_)
                | ServerMessage::ClientShellError { .. }
                | ServerMessage::DirectTerminalKeyboardProtocol { .. }
                | ServerMessage::ClientShellEndpointResponseChunk { .. }
                | ServerMessage::PaneSurfacePatch(_)
                | ServerMessage::EndpointControl { .. } => {}
            },
        }
        if before != crate::terminal_input::destination(self, 0) {
            self.input_epoch = self.input_epoch.wrapping_add(1);
            // Stored while the reader still holds the mailbox, so a UI thread
            // that finds the mailbox busy sees the epoch of the newest
            // completed publication (Link::send_verified).
            self.published_epoch
                .store(self.input_epoch, std::sync::atomic::Ordering::Release);
        }
    }

    /// A rejected command other than a rename: the link resolve, Find and
    /// navigation slots, and the status text.
    fn reject_command(&mut self, request_id: Option<String>, reason: String) {
        crate::terminal_links::resolve::reject(self, request_id.as_deref());
        crate::handoff_view::select_all::reject(self, request_id.as_deref());
        if self
            .search
            .ticket
            .as_ref()
            .is_some_and(|(_, id)| Some(id) == request_id.as_ref())
        {
            self.search.answer = Some(Err(crate::find::State::SendFailed));
        }
        crate::diagnostics::record("command_rejected");
        if request_id == self.pending_request {
            self.failed_request = request_id;
            self.pending_request = None;
        }
        self.status = reason;
    }

    fn receive_snapshot(&mut self, snapshot: Arc<ClientShellSnapshot>) {
        if self
            .boot
            .as_ref()
            .is_some_and(|boot| *boot != snapshot.boot_id)
        {
            return;
        }
        self.boot = Some(snapshot.boot_id.clone());
        if self
            .pending_snapshot
            .as_ref()
            .or(self.snapshot.as_ref())
            .is_some_and(|old| old.revision > snapshot.revision)
        {
            return;
        }
        if let Some(future) = self.future_surface.take() {
            if coherent(&snapshot, &future) {
                self.snapshot = Some(snapshot);
                self.pending_snapshot = None;
                self.show_surface(future, std::time::Instant::now());
                if let Some(images) = self.pending_surface_images.take() {
                    self.surface_images = images;
                }
                return;
            }
            if future.boot_id == snapshot.boot_id && future.projection_revision > snapshot.revision
            {
                self.future_surface = Some(future);
            }
        }
        if self
            .surface
            .as_ref()
            .zip(self.snapshot.as_ref())
            .is_some_and(|(surface, old)| {
                coherent(old, surface)
                    && same_input_projection(old, &snapshot)
                    && surface.projection_revision != snapshot.revision
            })
        {
            self.pending_snapshot = Some(snapshot);
            return;
        }
        if self
            .surface
            .as_ref()
            .is_some_and(|surface| !coherent(&snapshot, surface))
        {
            self.surface = None;
        }
        self.pending_snapshot = None;
        self.snapshot = Some(snapshot);
    }

    fn receive_surface(&mut self, surface: Arc<PaneSurfaceFrame>) {
        if self
            .boot
            .as_ref()
            .is_some_and(|boot| *boot != surface.boot_id)
        {
            return;
        }
        let latest = self.pending_snapshot.as_ref().or(self.snapshot.as_ref());
        if latest.is_none_or(|s| surface.projection_revision > s.revision) {
            if self.future_surface.as_ref().is_none_or(|old| {
                (surface.projection_revision, surface.surface_revision)
                    > (old.projection_revision, old.surface_revision)
            }) {
                self.future_surface = Some(surface);
            }
            return;
        }
        if let Some(pending) = &self.pending_snapshot {
            if !coherent(pending, &surface) {
                return;
            }
            self.snapshot = self.pending_snapshot.take();
        }
        if self
            .snapshot
            .as_ref()
            .is_some_and(|s| coherent(s, &surface))
            && self.surface.as_ref().is_none_or(|old| {
                old.projection_revision != surface.projection_revision
                    || old.surface_revision < surface.surface_revision
            })
        {
            if let Some(images) = self.pending_surface_images.take() {
                self.surface_images = images;
            }
            self.show_surface(surface, std::time::Instant::now());
        }
    }
}

fn same_input_projection(old: &ClientShellSnapshot, new: &ClientShellSnapshot) -> bool {
    // New protocol fields must make an explicit choice about input invalidation.
    let ClientShellSnapshot {
        boot_id,
        revision: _,
        config_diagnostic: _,
        product_announcement: _,
        update_available: _,
        update_install_command: _,
        server_keybindings_toml,
        latest_release_notes_available: _,
        integration_updates_available: _,
        worktree_directory: _,
        release_notes: _,
        focused_workspace_id,
        focused_tab_id,
        focused_pane_id,
        tab_bar_right: _,
        tab_bar_right_separator: _,
        agent_view_label: _,
        agent_order: _,
        workspaces: _,
        tabs: _,
        panes: _,
        agents: _,
        commands,
    } = new;
    if &old.boot_id != boot_id
        || &old.focused_workspace_id != focused_workspace_id
        || &old.focused_tab_id != focused_tab_id
        || &old.focused_pane_id != focused_pane_id
        || &old.server_keybindings_toml != server_keybindings_toml
        || &old.commands != commands
    {
        return false;
    }
    let zoomed = |snapshot: &ClientShellSnapshot| {
        snapshot
            .tabs
            .iter()
            .find(|tab| Some(&tab.tab_id) == snapshot.focused_tab_id.as_ref())
            .map(|tab| tab.zoomed)
    };
    zoomed(old) == zoomed(new) && input_panes(old).eq(input_panes(new))
}

fn input_panes(
    snapshot: &ClientShellSnapshot,
) -> impl Iterator<Item = (&str, &str, &str, bool, bool)> {
    snapshot
        .panes
        .iter()
        .filter(move |pane| Some(&pane.tab_id) == snapshot.focused_tab_id.as_ref())
        .map(|pane| {
            (
                pane.pane_id.as_str(),
                pane.workspace_id.as_str(),
                pane.tab_id.as_str(),
                pane.focused,
                pane.right_click_passthrough,
            )
        })
}

#[cfg(test)]
mod cursor_hold_tests;
#[cfg(test)]
mod tests;
